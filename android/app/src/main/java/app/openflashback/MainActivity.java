package app.openflashback;

import android.app.NativeActivity;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.Uri;

/** The window. Android itself starts the Rust library in it. */
public class MainActivity extends NativeActivity {
    /** Whether to simulate the camera. */
    boolean isDemo() {
        return false;
    }

    /** Android asks early here, and only the call below reaches the library. */
    @Override
    public void onTrimMemory(int level) {
        super.onTrimMemory(level);
        if (level != TRIM_MEMORY_UI_HIDDEN) {
            onLowMemory();
        }
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        Uri chosen = result == RESULT_OK && data != null ? data.getData() : null;
        String text = chosen == null ? null : chosen.toString();
        Bridge.send(request, Bridge.CHOSEN, 0, null, text);
    }

    @Override
    public void onRequestPermissionsResult(int request, String[] names, int[] results) {
        super.onRequestPermissionsResult(request, names, results);
        // Empty if the question was interrupted.
        boolean allowed = results.length > 0;
        for (int result : results) {
            allowed &= result == PackageManager.PERMISSION_GRANTED;
        }
        Bridge.send(request, Bridge.PERMISSION, allowed ? 1 : 0, null, null);
    }
}
