package app.openflashback;

import android.Manifest;
import android.app.Activity;
import android.content.Context;
import android.os.Build;
import android.os.Bundle;
import android.widget.Toast;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** Plans a made-up reminder. From there on it is like that of a real roll. */
public final class TestReminderActivity extends Activity {
    private static final int SECONDS = 10;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        if (Reminders.allowed(this)) {
            plan();
        } else if (Build.VERSION.SDK_INT >= 33) {
            if (state == null) {
                requestPermissions(new String[] {Manifest.permission.POST_NOTIFICATIONS}, 1);
            }
        } else {
            refuse();
        }
    }

    @Override
    public void onRequestPermissionsResult(int request, String[] names, int[] results) {
        super.onRequestPermissionsResult(request, names, results);
        if (Reminders.allowed(this)) {
            plan();
        } else {
            refuse();
        }
    }

    private void refuse() {
        end("Notifications are not allowed. Turn them on in the settings of the phone.");
    }

    private void plan() {
        try {
            // Keeps the real ones.
            JSONArray list = new JSONArray(getSharedPreferences("reminders", Context.MODE_PRIVATE)
                    .getString("list", "[]"));
            list.put(new JSONObject()
                    .put("at", System.currentTimeMillis() / 1000 + SECONDS)
                    .put("title", "Test roll")
                    .put("text", "This is a test. A real roll would be ready to develop now."));
            long[] times = new long[list.length()];
            String[] titles = new String[times.length];
            String[] texts = new String[times.length];
            for (int index = 0; index < times.length; index++) {
                JSONObject reminder = list.getJSONObject(index);
                times[index] = reminder.getLong("at");
                titles[index] = reminder.getString("title");
                texts[index] = reminder.getString("text");
            }
            Reminders.plan(this, times, titles, texts);
            end("The notification comes in about " + SECONDS + " seconds.");
        } catch (JSONException error) {
            end("The test failed: " + error.getMessage());
        }
    }

    private void end(String text) {
        Toast.makeText(getApplicationContext(), text, Toast.LENGTH_LONG).show();
        finish();
    }
}
