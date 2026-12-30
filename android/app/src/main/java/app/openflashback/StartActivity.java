package app.openflashback;

import android.Manifest;
import android.app.Activity;
import android.app.AlertDialog;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.os.Bundle;

/**
 * Android 10 and earlier need a permission for the folder Documents. It is
 * asked for once, before the app opens. Later versions never use this class.
 */
public final class StartActivity extends Activity {
    private static final String ASKED = "asked";

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        SharedPreferences notes = getSharedPreferences("start", MODE_PRIVATE);
        String storage = Manifest.permission.WRITE_EXTERNAL_STORAGE;
        boolean allowed = checkSelfPermission(storage) == PackageManager.PERMISSION_GRANTED;
        if (allowed || notes.getBoolean(ASKED, false)) {
            open();
            return;
        }
        new AlertDialog.Builder(this)
                .setMessage(R.string.storage_reason)
                .setCancelable(false)
                .setPositiveButton(R.string.next, (dialog, button) -> {
                    notes.edit().putBoolean(ASKED, true).apply();
                    requestPermissions(new String[] {storage}, 1);
                })
                .show();
    }

    @Override
    public void onRequestPermissionsResult(int request, String[] names, int[] results) {
        super.onRequestPermissionsResult(request, names, results);
        open();
    }

    private void open() {
        startActivity(new Intent(this, MainActivity.class));
        finish();
    }
}
