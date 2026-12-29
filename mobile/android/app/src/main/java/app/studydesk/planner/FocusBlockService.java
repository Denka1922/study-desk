package app.studydesk.planner;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.app.usage.UsageEvents;
import android.app.usage.UsageStatsManager;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.graphics.Color;
import android.graphics.PixelFormat;
import android.media.AudioManager;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.provider.Settings;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.View;
import android.view.WindowManager;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.TextView;

import androidx.core.app.NotificationCompat;

import java.util.Arrays;
import java.util.HashSet;
import java.util.Set;

/**
 * Looks which app is on the screen and covers it while it is one of the blocked ones.
 * It ends by itself at "until", so a block can never outlast the focus time. What it sees is not stored or sent.
 */
public class FocusBlockService extends Service {

    private static final String CHANNEL = "focus-block";
    private static final long LOOK_EVERY_MS = 500;

    private final Handler handler = new Handler(Looper.getMainLooper());
    private final Set<String> apps = new HashSet<>();
    private long until;
    private long seen;
    private String front = "";
    private String title = "";
    private String text = "";
    private String button = "";
    private View cover;

    private final Runnable look = new Runnable() {
        @Override
        public void run() {
            if (System.currentTimeMillis() >= until || !Settings.canDrawOverlays(FocusBlockService.this)) {
                stopSelf();
                return;
            }
            readFrontApp();
            if (apps.contains(front)) show();
            else hide();
            handler.postDelayed(this, LOOK_EVERY_MS);
        }
    };

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        String[] list = intent == null ? null : intent.getStringArrayExtra("apps");
        if (list == null) {
            stopSelf();
            return START_NOT_STICKY;
        }
        apps.clear();
        apps.addAll(Arrays.asList(list));
        until = intent.getLongExtra("until", 0);
        title = intent.getStringExtra("title");
        text = intent.getStringExtra("text");
        button = intent.getStringExtra("button");
        foreground();
        seen = System.currentTimeMillis() - 10_000;
        handler.removeCallbacks(look);
        handler.post(look);
        return START_REDELIVER_INTENT;
    }

    @Override
    public void onDestroy() {
        handler.removeCallbacks(look);
        hide();
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    private Intent openPlanner() {
        return getPackageManager().getLaunchIntentForPackage(getPackageName()).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
    }

    private void foreground() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            getSystemService(NotificationManager.class)
                    .createNotificationChannel(new NotificationChannel(CHANNEL, title, NotificationManager.IMPORTANCE_LOW));
        }
        Notification note = new NotificationCompat.Builder(this, CHANNEL)
                .setSmallIcon(android.R.drawable.ic_lock_idle_lock)
                .setContentTitle(title)
                .setContentText(text)
                .setContentIntent(PendingIntent.getActivity(this, 0, openPlanner(), PendingIntent.FLAG_IMMUTABLE))
                .setOngoing(true)
                .build();
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            startForeground(1, note, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE);
        } else {
            startForeground(1, note);
        }
    }

    private void readFrontApp() {
        long now = System.currentTimeMillis();
        UsageEvents events = getSystemService(UsageStatsManager.class).queryEvents(seen, now);
        UsageEvents.Event event = new UsageEvents.Event();
        while (events != null && events.hasNextEvent()) {
            events.getNextEvent(event);
            if (event.getEventType() == UsageEvents.Event.ACTIVITY_RESUMED) front = event.getPackageName();
        }
        // events can be written a little late, so look at the last second again next time
        seen = now - 1000;
    }

    private void show() {
        if (cover != null) return;
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setGravity(Gravity.CENTER);
        box.setBackgroundColor(Color.rgb(15, 23, 42));
        int pad = Math.round(32 * getResources().getDisplayMetrics().density);
        box.setPadding(pad, pad, pad, pad);
        box.addView(line(title, 24, pad / 2));
        box.addView(line(text, 16, pad));
        Button back = new Button(this);
        back.setText(button);
        back.setAllCaps(false);
        back.setOnClickListener(v -> startActivity(openPlanner()));
        box.addView(back, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT));
        int type = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                ? WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY
                : WindowManager.LayoutParams.TYPE_PHONE;
        // not focusable, so Back and Home keep working
        getSystemService(WindowManager.class).addView(box, new WindowManager.LayoutParams(
                WindowManager.LayoutParams.MATCH_PARENT, WindowManager.LayoutParams.MATCH_PARENT, type,
                WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
                PixelFormat.OPAQUE));
        cover = box;
        // stop a video or song that would keep playing behind the cover
        AudioManager audio = getSystemService(AudioManager.class);
        audio.dispatchMediaKeyEvent(new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_MEDIA_PAUSE));
        audio.dispatchMediaKeyEvent(new KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_MEDIA_PAUSE));
    }

    private TextView line(String words, int size, int below) {
        TextView view = new TextView(this);
        view.setText(words);
        view.setTextSize(size);
        view.setTextColor(Color.WHITE);
        view.setGravity(Gravity.CENTER);
        view.setPadding(0, 0, 0, below);
        return view;
    }

    private void hide() {
        if (cover == null) return;
        getSystemService(WindowManager.class).removeView(cover);
        cover = null;
    }
}
