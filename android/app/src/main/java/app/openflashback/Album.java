package app.openflashback;

import android.content.ContentResolver;
import android.content.ContentUris;
import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.media.MediaScannerConnection;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;
import android.provider.MediaStore;
import android.provider.MediaStore.MediaColumns;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.io.OutputStream;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;

/** The album of this app among the pictures of the phone. */
final class Album {
    private static final String NAME = "OpenFlashback";
    private static final String TYPE = "image/jpeg";

    private Album() {}

    /**
     * Adds a copy of a photo, which appears only when it is complete. An
     * earlier copy with the same name is replaced.
     */
    static void add(Context context, String photo, String name) throws IOException {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            store(context.getContentResolver(), new File(photo), name);
        } else {
            write(context, new File(photo), name);
        }
    }

    private static void store(ContentResolver resolver, File photo, String name)
            throws IOException {
        Uri photos = MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY);
        String folder = Environment.DIRECTORY_PICTURES + "/" + NAME + "/";
        String[] columns = {MediaColumns._ID, MediaColumns.SIZE};
        String same = MediaColumns.RELATIVE_PATH + "=? AND " + MediaColumns.DISPLAY_NAME + "=?";
        Uri old = null;
        try (Cursor cursor =
                resolver.query(photos, columns, same, new String[] {folder, name}, null)) {
            if (cursor != null && cursor.moveToFirst()) {
                if (cursor.getLong(1) == photo.length()) {
                    return;
                }
                old = ContentUris.withAppendedId(photos, cursor.getLong(0));
            }
        }
        if (old != null) {
            resolver.delete(old, null, null);
        }
        ContentValues values = new ContentValues();
        values.put(MediaColumns.DISPLAY_NAME, name);
        values.put(MediaColumns.MIME_TYPE, TYPE);
        values.put(MediaColumns.RELATIVE_PATH, folder);
        // Other apps do not see it yet.
        values.put(MediaColumns.IS_PENDING, 1);
        Uri copy = resolver.insert(photos, values);
        if (copy == null) {
            throw new IOException("the phone takes no photos");
        }
        boolean complete = false;
        try {
            try (OutputStream output = resolver.openOutputStream(copy)) {
                if (output == null) {
                    throw new FileNotFoundException();
                }
                Files.copy(photo.toPath(), output);
            }
            values.clear();
            values.put(MediaColumns.IS_PENDING, 0);
            resolver.update(copy, values, null, null);
            complete = true;
        } finally {
            if (!complete) {
                resolver.delete(copy, null, null);
            }
        }
    }

    /** Up to Android 9 it is a folder like any other. */
    private static void write(Context context, File photo, String name) throws IOException {
        File pictures =
                Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_PICTURES);
        File folder = new File(pictures, NAME);
        Files.createDirectories(folder.toPath());
        File target = new File(folder, name);
        File part = new File(folder, "." + name + ".part");
        try {
            Files.copy(photo.toPath(), part.toPath(), StandardCopyOption.REPLACE_EXISTING);
            Files.move(part.toPath(), target.toPath(), StandardCopyOption.REPLACE_EXISTING);
        } finally {
            Files.deleteIfExists(part.toPath());
        }
        MediaScannerConnection.scanFile(
                context, new String[] {target.getPath()}, new String[] {TYPE}, null);
    }
}
