package app.openflashback;

import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import java.io.IOException;
import java.security.GeneralSecurityException;
import java.security.Key;
import java.security.KeyStore;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.spec.GCMParameterSpec;

/** Encrypts with a key that never leaves the key store of the phone. */
final class Secrets {
    private static final String STORE = "AndroidKeyStore";
    private static final String NAME = "secrets";
    private static final String CIPHER = "AES/GCM/NoPadding";
    private static final int START = 12;
    private static final int CHECK_BITS = 128;

    private Secrets() {}

    private static Key find() throws GeneralSecurityException, IOException {
        KeyStore store = KeyStore.getInstance(STORE);
        store.load(null);
        return store.getKey(NAME, null);
    }

    private static Key make() throws GeneralSecurityException {
        KeyGenerator maker = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE);
        int use = KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT;
        maker.init(new KeyGenParameterSpec.Builder(NAME, use)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build());
        return maker.generateKey();
    }

    static synchronized byte[] encrypt(byte[] plain) throws GeneralSecurityException, IOException {
        Key key = find();
        Cipher cipher = Cipher.getInstance(CIPHER);
        // The phone chooses a new start value every time.
        cipher.init(Cipher.ENCRYPT_MODE, key != null ? key : make());
        byte[] start = cipher.getIV();
        byte[] secret = cipher.doFinal(plain);
        if (start.length != START) {
            throw new GeneralSecurityException("unexpected start value");
        }
        byte[] result = new byte[START + secret.length];
        System.arraycopy(start, 0, result, 0, START);
        System.arraycopy(secret, 0, result, START, secret.length);
        return result;
    }

    static synchronized byte[] decrypt(byte[] secret) throws GeneralSecurityException, IOException {
        Key key = find();
        if (key == null) {
            throw new GeneralSecurityException("the phone no longer has the key");
        }
        if (secret.length < START) {
            throw new GeneralSecurityException("the file is damaged");
        }
        Cipher cipher = Cipher.getInstance(CIPHER);
        cipher.init(Cipher.DECRYPT_MODE, key, new GCMParameterSpec(CHECK_BITS, secret, 0, START));
        return cipher.doFinal(secret, START, secret.length - START);
    }
}
