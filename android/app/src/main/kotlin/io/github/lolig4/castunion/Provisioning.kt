package io.github.lolig4.castunion

import android.content.Context
import java.io.File

/**
 * Certificate provisioning.
 *
 * A release APK carries a device-auth manifest (`certs.json`) baked into the
 * native library (`castunion-bundled-certs`); on first start the receiver
 * writes it into the app's private files dir, so the app works out of the box.
 *
 * An operator can still override it by pushing their own manifest — an existing
 * file always wins over the bundled one:
 *
 * ```sh
 * adb exec-out run-as io.github.lolig4.castunion \
 *     tee files/certs.json < ~/.castunion/certs.json > /dev/null
 * ```
 */
object Provisioning {
    private const val CERTS_FILE = "certs.json"

    /**
     * Absolute path to `certs.json` in the files dir. The file need not exist
     * yet: the receiver materializes a bundled manifest here on start when one
     * is embedded, and an operator-pushed file takes precedence.
     */
    fun certsPath(context: Context): String = File(context.filesDir, CERTS_FILE).absolutePath
}
