package app.openflashback;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;
import android.os.PowerManager;

/** Keeps a transfer going while the user does something else. */
public final class BusyService extends Service {
    private static final String CHANNEL = "busy";
    private static final long LONGEST = 60 * 60 * 1000;

    private PowerManager.WakeLock awake;

    static void set(Context context, boolean busy) {
        Intent intent = new Intent(context, BusyService.class);
        if (busy) {
            context.startService(intent);
        } else {
            context.stopService(intent);
        }
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int number) {
        getSystemService(NotificationManager.class)
                .createNotificationChannel(new NotificationChannel(
                        CHANNEL,
                        getString(R.string.channel_busy),
                        NotificationManager.IMPORTANCE_LOW));
        Notification notification = new Notification.Builder(this, CHANNEL)
                .setSmallIcon(R.drawable.ic_notification)
                .setColor(getColor(R.color.brand))
                .setContentTitle(getString(R.string.busy))
                .setContentIntent(Reminders.open(this))
                .setOngoing(true)
                .build();
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(2, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE);
        } else {
            startForeground(2, notification);
        }
        if (awake == null) {
            awake = getSystemService(PowerManager.class)
                    .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "openflashback:busy");
            awake.acquire(LONGEST);
        }
        return START_NOT_STICKY;
    }

    @Override
    public void onDestroy() {
        if (awake != null && awake.isHeld()) {
            awake.release();
        }
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
