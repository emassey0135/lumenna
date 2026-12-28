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

/**
 * Whether looking on this network ([finding]) or waiting with a code may be chosen now: the way
 * under way is not offered again, the other is gone over to, and neither while the words are asked
 * about or agreed to.
 */
fun PairingView?.offers(finding: Boolean): Boolean = this == null || !running || (waiting && this.finding != finding)

/** Whether the other device's code may be entered now: also while this one looks or waits, which it takes the place of. */
val PairingView?.takesCode: Boolean get() = this == null || !running || waiting
