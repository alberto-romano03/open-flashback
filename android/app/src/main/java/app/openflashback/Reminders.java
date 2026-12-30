package app.openflashback;

import android.app.AlarmManager;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * Tells the user when a roll can be developed, also when the app is closed.
 * Only the next reminder has an alarm, so nothing runs in between.
 */
public final class Reminders extends BroadcastReceiver {
    private static final String CHANNEL = "ready";
    private static final String LIST = "list";

    private static SharedPreferences notes(Context context) {
        return context.getSharedPreferences("reminders", Context.MODE_PRIVATE);
    }

    static boolean allowed(Context context) {
        return context.getSystemService(NotificationManager.class).areNotificationsEnabled();
    }

    /** Replaces all reminders. Times are seconds since 1970. */
    static void plan(Context context, long[] times, String[] titles, String[] texts)
            throws JSONException {
        JSONArray list = new JSONArray();
        for (int index = 0; index < times.length; index++) {
            list.put(new JSONObject()
                    .put("at", times[index])
                    .put("title", titles[index])
                    .put("text", texts[index]));
        }
        save(context, list);
    }

    private static void save(Context context, JSONArray list) {
        notes(context).edit().putString(LIST, list.toString()).apply();
        long next = Long.MAX_VALUE;
        for (int index = 0; index < list.length(); index++) {
            next = Math.min(next, list.optJSONObject(index).optLong("at"));
        }
        AlarmManager alarms = context.getSystemService(AlarmManager.class);
        PendingIntent alarm = PendingIntent.getBroadcast(
                context,
                0,
                new Intent(context, Reminders.class),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        if (next == Long.MAX_VALUE) {
            alarms.cancel(alarm);
        } else {
            // Android may be some minutes late, which saves power.
            alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, next * 1000, alarm);
        }
    }

    /** An alarm, or the phone or the app was started anew and forgot it. */
    @Override
    public void onReceive(Context context, Intent intent) {
        JSONArray list;
        try {
            list = new JSONArray(notes(context).getString(LIST, "[]"));
        } catch (JSONException error) {
            return;
        }
        long now = System.currentTimeMillis() / 1000;
        JSONArray later = new JSONArray();
        for (int index = 0; index < list.length(); index++) {
            JSONObject reminder = list.optJSONObject(index);
            if (reminder.optLong("at") > now) {
                later.put(reminder);
            } else {
                show(context, reminder);
            }
        }
        save(context, later);
    }

    private static void show(Context context, JSONObject reminder) {
        NotificationManager manager = context.getSystemService(NotificationManager.class);
        manager.createNotificationChannel(new NotificationChannel(
                CHANNEL,
                context.getString(R.string.channel_ready),
                NotificationManager.IMPORTANCE_DEFAULT));
        String title = reminder.optString("title");
        Notification notification = new Notification.Builder(context, CHANNEL)
                .setSmallIcon(R.drawable.ic_notification)
                .setColor(context.getColor(R.color.brand))
                .setContentTitle(title)
                .setContentText(reminder.optString("text"))
                .setContentIntent(open(context))
                .setAutoCancel(true)
                .build();
        manager.notify(title, 1, notification);
    }

    static PendingIntent open(Context context) {
        Intent intent = new Intent(context, MainActivity.class);
        return PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_IMMUTABLE);
    }
}
