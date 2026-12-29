package app.studydesk.planner;

import android.app.AppOpsManager;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.Process;
import android.provider.Settings;

import androidx.core.content.ContextCompat;

import com.getcapacitor.JSObject;
import com.getcapacitor.Plugin;
import com.getcapacitor.PluginCall;
import com.getcapacitor.PluginMethod;
import com.getcapacitor.annotation.CapacitorPlugin;

/**
 * Focus mode's app blocking: asks for the two permissions it needs and runs FocusBlockService.
 * Which apps, until when and the words on the cover come from the interface (ui-rs/src/blocker.rs).
 */
@CapacitorPlugin(name = "FocusBlock")
public class FocusBlockPlugin extends Plugin {

    @PluginMethod
    public void status(PluginCall call) {
        JSObject result = new JSObject();
        result.put("usage", usageAllowed(getContext()));
        result.put("overlay", Settings.canDrawOverlays(getContext()));
        call.resolve(result);
    }

    @PluginMethod
    public void allow(PluginCall call) {
        Uri self = Uri.parse("package:" + getContext().getPackageName());
        Intent intent = "usage".equals(call.getString("what"))
                ? new Intent(Settings.ACTION_USAGE_ACCESS_SETTINGS)
                : new Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, self);
        try {
            getActivity().startActivity(intent);
        } catch (Exception e) {
            // some phones do not have that page; the app's own page leads to it
            getActivity().startActivity(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, self));
        }
        call.resolve();
    }

    @PluginMethod
    public void start(PluginCall call) {
        Context context = getContext();
        if (!usageAllowed(context) || !Settings.canDrawOverlays(context)) {
            call.reject("permission");
            return;
        }
        try {
            Intent intent = new Intent(context, FocusBlockService.class);
            intent.putExtra("until", call.getData().optLong("until"));
            intent.putExtra("apps", call.getArray("apps").<String>toList().toArray(new String[0]));
            intent.putExtra("title", call.getString("title", ""));
            intent.putExtra("text", call.getString("text", ""));
            intent.putExtra("button", call.getString("button", ""));
            ContextCompat.startForegroundService(context, intent);
            call.resolve();
        } catch (Exception e) {
            call.reject("failed");
        }
    }

    @PluginMethod
    public void stop(PluginCall call) {
        getContext().stopService(new Intent(getContext(), FocusBlockService.class));
        call.resolve();
    }

    private static boolean usageAllowed(Context context) {
        AppOpsManager ops = (AppOpsManager) context.getSystemService(Context.APP_OPS_SERVICE);
        int mode = Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q
                ? ops.unsafeCheckOpNoThrow(AppOpsManager.OPSTR_GET_USAGE_STATS, Process.myUid(), context.getPackageName())
                : ops.checkOpNoThrow(AppOpsManager.OPSTR_GET_USAGE_STATS, Process.myUid(), context.getPackageName());
        return mode == AppOpsManager.MODE_ALLOWED;
    }
}
