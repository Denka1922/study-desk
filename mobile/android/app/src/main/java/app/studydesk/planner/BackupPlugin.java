package app.studydesk.planner;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;

import androidx.activity.result.ActivityResult;

import com.getcapacitor.JSObject;
import com.getcapacitor.Plugin;
import com.getcapacitor.PluginCall;
import com.getcapacitor.PluginMethod;
import com.getcapacitor.annotation.ActivityCallback;
import com.getcapacitor.annotation.CapacitorPlugin;

import java.io.OutputStream;
import java.nio.charset.StandardCharsets;

/** Saves the backup file where the user chooses, with Android's own "save as" screen. No storage permission needed. */
@CapacitorPlugin(name = "Backup")
public class BackupPlugin extends Plugin {

    private String text;

    @PluginMethod
    public void save(PluginCall call) {
        String name = call.getString("name", "study-desk-backup.json");
        text = call.getString("text");
        if (text == null) {
            call.reject("bad");
            return;
        }
        // Capacitor copies the call's data into the saved screen state; a large backup there would crash the app.
        call.getData().remove("text");
        Intent intent = new Intent(Intent.ACTION_CREATE_DOCUMENT);
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        intent.setType("application/json");
        intent.putExtra(Intent.EXTRA_TITLE, name);
        startActivityForResult(call, intent, "saved");
    }

    @ActivityCallback
    private void saved(PluginCall call, ActivityResult result) {
        if (call == null) {
            return;
        }
        String content = text;
        text = null;
        Uri uri = result.getResultCode() == Activity.RESULT_OK && result.getData() != null ? result.getData().getData() : null;
        if (uri == null) {
            call.resolve(new JSObject().put("saved", false));
            return;
        }
        if (content == null) {
            // Android closed the app while the screen was open, so the text is gone: say it was not saved.
            call.reject("lost");
            return;
        }
        execute(() -> {
            try (OutputStream out = getContext().getContentResolver().openOutputStream(uri, "wt")) {
                out.write(content.getBytes(StandardCharsets.UTF_8));
            } catch (Exception e) {
                call.reject("write");
                return;
            }
            call.resolve(new JSObject().put("saved", true));
        });
    }
}
