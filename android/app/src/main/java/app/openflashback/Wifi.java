package app.openflashback;

import android.content.Context;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.NetworkRequest;
import android.net.wifi.WifiConfiguration;
import android.net.wifi.WifiManager;
import android.net.wifi.WifiNetworkSpecifier;
import android.os.Build;

/** The network of the camera, which only this app uses while it is joined. */
final class Wifi extends ConnectivityManager.NetworkCallback {
    private final long id;
    private final ConnectivityManager networks;
    private final WifiManager wifi;
    /** Android 9 and earlier. */
    private String wanted;
    private int added = -1;
    private boolean left;

    private Wifi(Context context, long id) {
        this.id = id;
        networks = context.getSystemService(ConnectivityManager.class);
        wifi = context.getApplicationContext().getSystemService(WifiManager.class);
    }

    static boolean isOn(Context context) {
        WifiManager wifi = context.getApplicationContext().getSystemService(WifiManager.class);
        return wifi != null && wifi.isWifiEnabled();
    }

    /** An empty password means an open network. */
    static Wifi join(Context context, long id, String name, String password, int timeout) {
        Wifi joined = new Wifi(context, id);
        NetworkRequest.Builder request = new NetworkRequest.Builder()
                .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
                .removeCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET);
        if (Build.VERSION.SDK_INT >= 29) {
            WifiNetworkSpecifier.Builder network = new WifiNetworkSpecifier.Builder().setSsid(name);
            if (!password.isEmpty()) {
                network.setWpa2Passphrase(password);
            }
            request.setNetworkSpecifier(network.build());
            joined.networks.requestNetwork(request.build(), joined, timeout);
        } else {
            joined.joinOld(name, password);
            joined.networks.registerNetworkCallback(request.build(), joined);
        }
        return joined;
    }

    @SuppressWarnings("deprecation")
    private void joinOld(String name, String password) {
        wanted = "\"" + name + "\"";
        WifiConfiguration network = new WifiConfiguration();
        network.SSID = wanted;
        if (password.isEmpty()) {
            network.allowedKeyManagement.set(WifiConfiguration.KeyMgmt.NONE);
        } else {
            network.preSharedKey = "\"" + password + "\"";
        }
        added = wifi.addNetwork(network);
        if (added == -1 || !wifi.enableNetwork(added, true)) {
            leaveOld();
            throw new IllegalStateException("this version of Android does not let the app join it");
        }
    }

    synchronized void leave() {
        left = true;
        networks.bindProcessToNetwork(null);
        networks.unregisterNetworkCallback(this);
        leaveOld();
    }

    @SuppressWarnings("deprecation")
    private void leaveOld() {
        if (added != -1) {
            wifi.removeNetwork(added);
            wifi.reconnect();
        }
    }

    @Override
    @SuppressWarnings("deprecation")
    public synchronized void onAvailable(Network network) {
        // The one that the phone was on before counts as well on Android 9.
        if (left || wanted != null && !wanted.equals(wifi.getConnectionInfo().getSSID())) {
            return;
        }
        // Otherwise Android would send everything over mobile data, because
        // the camera has no internet.
        boolean bound = networks.bindProcessToNetwork(network);
        Bridge.send(id, bound ? Bridge.JOINED : Bridge.NOT_JOINED, 0, null, null);
    }

    @Override
    public void onUnavailable() {
        Bridge.send(id, Bridge.NOT_JOINED, 0, null, null);
    }
}
