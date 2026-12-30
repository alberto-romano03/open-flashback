package app.openflashback;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;

/** Lets the app that the user shares with read copies of photos, nothing else. */
public final class SharedFiles extends ContentProvider {
    static File folder(Context context) {
        return new File(context.getCacheDir(), "shared");
    }

    static String folderPath(Context context) {
        return folder(context).getPath();
    }

    static Uri uri(Context context, String file) {
        return new Uri.Builder()
                .scheme("content")
                .authority(context.getPackageName() + ".shared")
                .path(file)
                .build();
    }

    private File file(Uri uri) throws FileNotFoundException {
        try {
            File folder = folder(getContext()).getCanonicalFile();
            File file = new File(folder, String.valueOf(uri.getPath())).getCanonicalFile();
            if (file.getPath().startsWith(folder.getPath() + File.separator) && file.isFile()) {
                return file;
            }
        } catch (IOException error) {
            // The same answer as below.
        }
        throw new FileNotFoundException();
    }

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        if (!"r".equals(mode)) {
            throw new FileNotFoundException();
        }
        return ParcelFileDescriptor.open(file(uri), ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override
    public String getType(Uri uri) {
        String name = String.valueOf(uri.getPath());
        if (name.endsWith(".jpg")) {
            return "image/jpeg";
        }
        return name.endsWith(".zip") ? "application/zip" : "application/octet-stream";
    }

    @Override
    public Cursor query(
            Uri uri, String[] columns, String filter, String[] values, String order) {
        String[] wanted = columns != null
                ? columns
                : new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE};
        MatrixCursor cursor = new MatrixCursor(wanted, 1);
        try {
            File file = file(uri);
            MatrixCursor.RowBuilder row = cursor.newRow();
            for (String column : wanted) {
                if (OpenableColumns.DISPLAY_NAME.equals(column)) {
                    row.add(file.getName());
                } else {
                    row.add(OpenableColumns.SIZE.equals(column) ? file.length() : null);
                }
            }
        } catch (FileNotFoundException error) {
            // An empty list says that it is gone.
        }
        return cursor;
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        return null;
    }

    @Override
    public int update(Uri uri, ContentValues values, String filter, String[] arguments) {
        return 0;
    }

    @Override
    public int delete(Uri uri, String filter, String[] arguments) {
        return 0;
    }
}
