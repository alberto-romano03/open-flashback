package app.openflashback;

import android.bluetooth.BluetoothAdapter;
import android.bluetooth.BluetoothDevice;
import android.bluetooth.BluetoothManager;
import android.bluetooth.le.BluetoothLeScanner;
import android.bluetooth.le.ScanCallback;
import android.bluetooth.le.ScanRecord;
import android.bluetooth.le.ScanResult;
import android.bluetooth.le.ScanSettings;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.PackageManager;
import android.location.LocationManager;
import android.os.Build;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/** Looks for Bluetooth devices that send data of one company. */
final class Scanner extends ScanCallback {
    // The same numbers are in crates/platform-android/src/bluetooth.rs.
    private static final int READY = 0;
    private static final int MISSING = 1;
    private static final int OFF = 2;
    private static final int NO_LOCATION = 3;

    /** Android knows how to reach these. An address alone may not be enough. */
    private static final Map<String, BluetoothDevice> SEEN = new HashMap<>();

    private final Context context;
    private final long id;
    private final int company;
    private BluetoothLeScanner scanner;

    private final BroadcastReceiver radio = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            int state = intent.getIntExtra(BluetoothAdapter.EXTRA_STATE, 0);
            if (state == BluetoothAdapter.STATE_TURNING_OFF || state == BluetoothAdapter.STATE_OFF) {
                Bridge.send(id, Bridge.STOPPED, 0, null, null);
            }
        }
    };

    private Scanner(Context context, long id, int company) {
        this.context = context.getApplicationContext();
        this.id = id;
        this.company = company;
    }

    static BluetoothAdapter adapter(Context context) {
        BluetoothManager manager = context.getSystemService(BluetoothManager.class);
        return manager == null ? null : manager.getAdapter();
    }

    static int state(Context context) {
        PackageManager features = context.getPackageManager();
        BluetoothAdapter adapter = adapter(context);
        if (adapter == null || !features.hasSystemFeature(PackageManager.FEATURE_BLUETOOTH_LE)) {
            return MISSING;
        }
        if (!adapter.isEnabled()) {
            return OFF;
        }
        // Up to Android 11 nothing is found without it.
        if (Build.VERSION.SDK_INT >= 28 && Build.VERSION.SDK_INT <= 30) {
            LocationManager location = context.getSystemService(LocationManager.class);
            if (location != null && !location.isLocationEnabled()) {
                return NO_LOCATION;
            }
        }
        return READY;
    }

    static BluetoothDevice device(Context context, String address) {
        synchronized (SEEN) {
            BluetoothDevice device = SEEN.get(address);
            return device != null ? device : adapter(context).getRemoteDevice(address);
        }
    }

    static Scanner start(Context context, long id, int company) {
        Scanner scan = new Scanner(context, id, company);
        scan.scanner = adapter(context).getBluetoothLeScanner();
        if (scan.scanner == null) {
            throw new IllegalStateException("Bluetooth is off");
        }
        ScanSettings settings = new ScanSettings.Builder()
                .setScanMode(ScanSettings.SCAN_MODE_LOW_LATENCY)
                .build();
        scan.scanner.startScan(null, settings, scan);
        scan.context.registerReceiver(
                scan.radio, new IntentFilter(BluetoothAdapter.ACTION_STATE_CHANGED));
        return scan;
    }

    void stop() {
        context.unregisterReceiver(radio);
        BluetoothAdapter adapter = adapter(context);
        if (adapter != null && adapter.isEnabled()) {
            scanner.stopScan(this);
        }
    }

    @Override
    public void onScanResult(int type, ScanResult result) {
        ScanRecord record = result.getScanRecord();
        byte[] data = record == null ? null : record.getManufacturerSpecificData(company);
        if (data == null) {
            return;
        }
        BluetoothDevice device = result.getDevice();
        synchronized (SEEN) {
            SEEN.put(device.getAddress(), device);
        }
        Bridge.send(id, Bridge.SEEN, result.getRssi(), data, device.getAddress());
    }

    @Override
    public void onBatchScanResults(List<ScanResult> results) {
        for (ScanResult result : results) {
            onScanResult(0, result);
        }
    }

    @Override
    public void onScanFailed(int code) {
        Bridge.send(id, Bridge.STOPPED, code, null, null);
    }
}
