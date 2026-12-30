package app.openflashback;

/** Hands everything that Android tells the app later to the Rust library. */
final class Bridge {
    // The same numbers are in crates/platform-android/src/events.rs.
    static final int CHOSEN = 1;
    static final int PERMISSION = 2;
    /** Only that there will be no other answer. */
    static final int FAILED = 3;
    static final int SEEN = 10;
    static final int STOPPED = 11;
    static final int LINK = 20;
    static final int MTU = 21;
    static final int SERVICES = 22;
    static final int READ = 23;
    static final int WRITTEN = 24;
    static final int JOINED = 30;
    static final int NOT_JOINED = 31;

    private Bridge() {}

    static native void event(long id, int kind, int code, byte[] data, String text);

    static void send(long id, int kind, int code, byte[] data, String text) {
        try {
            event(id, kind, code, data, text);
        } catch (UnsatisfiedLinkError error) {
            // The library is not there yet, so nobody waits for this.
        }
    }
}
