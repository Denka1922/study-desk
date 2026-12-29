package app.studydesk.planner;

import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.provider.Settings;

import androidx.core.content.FileProvider;

import com.getcapacitor.Plugin;
import com.getcapacitor.PluginCall;
import com.getcapacitor.PluginMethod;
import com.getcapacitor.annotation.CapacitorPlugin;

import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.security.MessageDigest;

/**
 * Downloads the APK of a newer release, checks its SHA-256 and hands it to Android's installer.
 * Android always asks the user before installing, and refuses a file signed with another key.
 */
@CapacitorPlugin(name = "AppUpdate")
public class AppUpdatePlugin extends Plugin {

    private static final String APK_URL = "https://github\\.com/Denka1922/study-desk/releases/download/v?\\d+\\.\\d+\\.\\d+/[A-Za-z0-9._-]+\\.apk";
    private static final long MAX_BYTES = 200L * 1024 * 1024;

    private volatile boolean busy;

    @PluginMethod
    public void install(PluginCall call) {
        String url = call.getString("url", "");
        String sha256 = call.getString("sha256", "");
        if (!url.matches(APK_URL) || !sha256.matches("[0-9a-f]{64}")) {
            call.reject("bad");
            return;
        }
        Context context = getContext();
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && !context.getPackageManager().canRequestPackageInstalls()) {
            // the user has to allow "install unknown apps" for this app once
            getActivity().startActivity(new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:" + context.getPackageName())));
            call.reject("allow");
            return;
        }
        if (busy) {
            call.reject("busy");
            return;
        }
        busy = true;
        new Thread(() -> {
            try {
                open(context, download(context, url, sha256));
                call.resolve();
            } catch (Exception e) {
                call.reject("failed");
            } finally {
                busy = false;
            }
        }).start();
    }

    private static File download(Context context, String url, String sha256) throws Exception {
        File dir = new File(context.getCacheDir(), "update");
        if (!dir.isDirectory() && !dir.mkdirs()) throw new Exception("no folder");
        File apk = new File(dir, "study-desk.apk");
        MessageDigest digest = MessageDigest.getInstance("SHA-256");
        HttpURLConnection connection = (HttpURLConnection) new URL(url).openConnection();
        connection.setConnectTimeout(15000);
        connection.setReadTimeout(30000);
        try {
            if (connection.getResponseCode() != 200 || !"https".equals(connection.getURL().getProtocol())) throw new Exception("no file");
            try (InputStream in = connection.getInputStream(); OutputStream out = new FileOutputStream(apk)) {
                byte[] buffer = new byte[65536];
                long total = 0;
                for (int n = in.read(buffer); n != -1; n = in.read(buffer)) {
                    total += n;
                    if (total > MAX_BYTES) throw new Exception("too big");
                    digest.update(buffer, 0, n);
                    out.write(buffer, 0, n);
                }
            }
        } finally {
            connection.disconnect();
        }
        StringBuilder hex = new StringBuilder();
        for (byte b : digest.digest()) hex.append(String.format("%02x", b & 0xff));
        if (!hex.toString().equals(sha256)) {
            apk.delete();
            throw new Exception("checksum");
        }
        return apk;
    }

    private static void open(Context context, File apk) {
        Uri uri = FileProvider.getUriForFile(context, context.getPackageName() + ".fileprovider", apk);
        Intent intent = new Intent(Intent.ACTION_VIEW);
        intent.setDataAndType(uri, "application/vnd.android.package-archive");
        intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_ACTIVITY_NEW_TASK);
        context.startActivity(intent);
    }
}
