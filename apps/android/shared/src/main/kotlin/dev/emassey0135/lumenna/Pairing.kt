package dev.emassey0135.lumenna

import android.content.Context
import android.os.Build
import dev.emassey0135.lumenna.app.DevicesEvent
import dev.emassey0135.lumenna.app.PairEvent
import dev.emassey0135.lumenna.app.PairingView
import dev.emassey0135.lumenna.app.ShellEvent

/** This device's name, as the other devices will list it until someone renames it. */
fun deviceName(context: Context): String =
    android.provider.Settings.Global.getString(context.contentResolver, android.provider.Settings.Global.DEVICE_NAME)
        ?: Build.MODEL

/**
 * What waiting or joining ([events]) sends, on a screen that stays open past a pairing: a device
 * paired closes the app's pairing ([open]), and nothing more is paired until one is opened again,
 * by this device's [name]. One open is left as it is, or its wait would be lost.
 */
fun pairing(open: PairingView?, name: String, vararg events: PairEvent): Array<ShellEvent> {
    val first = if (open == null) listOf(PairEvent.Open(name)) else emptyList()
    return (first + events).map { ShellEvent.Devices(DevicesEvent.Pair(it)) }.toTypedArray()
}
