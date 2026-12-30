package app.openflashback;

import android.bluetooth.BluetoothDevice;
import android.bluetooth.BluetoothGatt;
import android.bluetooth.BluetoothGattCallback;
import android.bluetooth.BluetoothGattCharacteristic;
import android.bluetooth.BluetoothGattService;
import android.bluetooth.BluetoothProfile;
import android.bluetooth.BluetoothStatusCodes;
import android.content.Context;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import java.util.UUID;

/** A connection to one Bluetooth device. The caller waits between two orders. */
final class Link extends BluetoothGattCallback {
    private final long id;
    private BluetoothGatt gatt;
    private BluetoothGattService service;
    private boolean closed;

    private Link(long id) {
        this.id = id;
    }

    static Link connect(Context context, long id, String address) {
        Link link = new Link(id);
        BluetoothDevice device = Scanner.device(context, address);
        Context app = context.getApplicationContext();
        // Some phones connect only from the main thread.
        new Handler(Looper.getMainLooper()).post(() -> link.open(app, device));
        return link;
    }

    private synchronized void open(Context context, BluetoothDevice device) {
        if (closed) {
            return;
        }
        try {
            gatt = device.connectGatt(context, false, this, BluetoothDevice.TRANSPORT_LE);
        } catch (SecurityException error) {
            // The same answer as below.
        }
        if (gatt == null) {
            Bridge.send(id, Bridge.LINK, 0, null, null);
        }
    }

    boolean requestMtu(int size) {
        return gatt.requestMtu(size);
    }

    boolean discover() {
        return gatt.discoverServices();
    }

    boolean choose(String uuid) {
        service = gatt.getService(UUID.fromString(uuid));
        return service != null;
    }

    private BluetoothGattCharacteristic find(String uuid) {
        return service.getCharacteristic(UUID.fromString(uuid));
    }

    boolean has(String uuid) {
        return find(uuid) != null;
    }

    boolean read(String uuid) {
        return gatt.readCharacteristic(find(uuid));
    }

    @SuppressWarnings("deprecation")
    boolean write(String uuid, byte[] value) {
        BluetoothGattCharacteristic characteristic = find(uuid);
        int confirmed = BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT;
        if (Build.VERSION.SDK_INT >= 33) {
            return gatt.writeCharacteristic(characteristic, value, confirmed)
                    == BluetoothStatusCodes.SUCCESS;
        }
        characteristic.setWriteType(confirmed);
        characteristic.setValue(value);
        return gatt.writeCharacteristic(characteristic);
    }

    synchronized void disconnect() {
        if (gatt != null) {
            gatt.disconnect();
        }
    }

    synchronized void close() {
        closed = true;
        if (gatt != null) {
            gatt.close();
        }
    }

    @Override
    public void onConnectionStateChange(BluetoothGatt gatt, int status, int state) {
        int connected = state == BluetoothProfile.STATE_CONNECTED ? 1 : 0;
        Bridge.send(id, Bridge.LINK, connected, null, String.valueOf(status));
    }

    @Override
    public void onMtuChanged(BluetoothGatt gatt, int size, int status) {
        Bridge.send(id, Bridge.MTU, status, null, null);
    }

    @Override
    public void onServicesDiscovered(BluetoothGatt gatt, int status) {
        Bridge.send(id, Bridge.SERVICES, status, null, null);
    }

    // Android 13 and later.
    @Override
    public void onCharacteristicRead(
            BluetoothGatt gatt, BluetoothGattCharacteristic from, byte[] value, int status) {
        Bridge.send(id, Bridge.READ, status, value, null);
    }

    // Android 12 and earlier.
    @Override
    @SuppressWarnings("deprecation")
    public void onCharacteristicRead(
            BluetoothGatt gatt, BluetoothGattCharacteristic from, int status) {
        if (Build.VERSION.SDK_INT < 33) {
            Bridge.send(id, Bridge.READ, status, from.getValue(), null);
        }
    }

    @Override
    public void onCharacteristicWrite(
            BluetoothGatt gatt, BluetoothGattCharacteristic to, int status) {
        Bridge.send(id, Bridge.WRITTEN, status, null, null);
    }
}
