package app.openflashback;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.ContentResolver;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.net.Uri;
import android.provider.DocumentsContract;
import android.provider.OpenableColumns;
import android.provider.Settings;
import android.widget.Toast;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;

/** Permissions, and what other apps do for this one: choosing, showing, sharing. */
final class Phone {
    private static final String FILES = "com.android.externalstorage.documents";

    private Phone() {}

    static boolean allowed(Context context, String[] permissions) {
        for (String permission : permissions) {
            if (context.checkSelfPermission(permission) != PackageManager.PERMISSION_GRANTED) {
                return false;
            }
        }
        return true;
    }

    static void ask(Activity activity, int request, String[] permissions) {
        activity.runOnUiThread(() -> activity.requestPermissions(permissions, request));
    }

    static void openSettings(Activity activity) {
        Uri app = Uri.fromParts("package", activity.getPackageName(), null);
        Intent intent = new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, app);
        activity.runOnUiThread(() -> activity.startActivity(intent));
    }

    /** `start` is where the list opens, for example `primary:Documents`. */
    static void chooseFolder(Activity activity, int request, String start) {
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
        intent.putExtra(
                DocumentsContract.EXTRA_INITIAL_URI,
                DocumentsContract.buildDocumentUri(FILES, start));
        choose(activity, request, intent);
    }

    static void chooseFile(Activity activity, int request, String type) {
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
        intent.addCategory(Intent.CATEGORY_OPENABLE);
        intent.setType(type);
        choose(activity, request, intent);
    }

    private static void choose(Activity activity, int request, Intent intent) {
        activity.runOnUiThread(() -> {
            try {
                activity.startActivityForResult(intent, request);
            } catch (ActivityNotFoundException error) {
                Bridge.send(request, Bridge.FAILED, 0, null, null);
            }
        });
    }

    /** Who offers a chosen folder, and its name there, on two lines. */
    static String describe(String folder) {
        Uri uri = Uri.parse(folder);
        return uri.getAuthority() + "\n" + DocumentsContract.getTreeDocumentId(uri);
    }

    /** The name that the user sees. */
    static String nameOf(Context context, String file) {
        String[] columns = {OpenableColumns.DISPLAY_NAME};
        ContentResolver resolver = context.getContentResolver();
        try (Cursor cursor = resolver.query(Uri.parse(file), columns, null, null, null)) {
            return cursor != null && cursor.moveToFirst() ? cursor.getString(0) : null;
        }
    }

    /** Copies a chosen file, but not more than `limit` bytes. */
    static void copy(Context context, String file, String target, long limit) throws IOException {
        ContentResolver resolver = context.getContentResolver();
        try (InputStream input = resolver.openInputStream(Uri.parse(file));
                OutputStream output = new FileOutputStream(target)) {
            if (input == null) {
                throw new FileNotFoundException();
            }
            byte[] buffer = new byte[64 * 1024];
            long left = limit;
            for (int count; (count = input.read(buffer)) >= 0; ) {
                left -= count;
                if (left < 0) {
                    throw new IOException("the file is too large");
                }
                output.write(buffer, 0, count);
            }
        }
    }

    /** Opens a folder, for example `primary:Documents`, in the app for files. */
    static void show(Activity activity, String folder) {
        Uri uri = DocumentsContract.buildDocumentUri(FILES, folder);
        Intent intent = new Intent(Intent.ACTION_VIEW);
        intent.setDataAndType(uri, DocumentsContract.Document.MIME_TYPE_DIR);
        activity.startActivity(intent);
    }

    /** Files of {@link SharedFiles}, by their path below its folder. */
    static void share(Activity activity, String title, String type, String[] files) {
        ArrayList<Uri> uris = new ArrayList<>();
        for (String file : files) {
            uris.add(SharedFiles.uri(activity, file));
        }
        Intent intent;
        if (uris.size() == 1) {
            intent = new Intent(Intent.ACTION_SEND);
            intent.putExtra(Intent.EXTRA_STREAM, uris.get(0));
        } else {
            intent = new Intent(Intent.ACTION_SEND_MULTIPLE);
            intent.putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris);
        }
        intent.setType(type);
        intent.putExtra(Intent.EXTRA_SUBJECT, title);
        // The permission to read goes to the files in here.
        ClipData clip = ClipData.newRawUri(title, uris.get(0));
        for (Uri uri : uris.subList(1, uris.size())) {
            clip.addItem(new ClipData.Item(uri));
        }
        intent.setClipData(clip);
        intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        activity.runOnUiThread(() -> activity.startActivity(Intent.createChooser(intent, title)));
    }

    static void say(Activity activity, String text) {
        activity.runOnUiThread(() -> Toast.makeText(activity, text, Toast.LENGTH_LONG).show());
    }
}
