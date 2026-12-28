package dev.emassey0135.lumenna

import dev.emassey0135.lumenna.app.LinkSynced
import java.io.InputStream
import java.io.OutputStream
import java.util.concurrent.LinkedBlockingQueue
import kotlin.concurrent.thread

/** Two devices' stores synced both ways, as a phone's and a watch's are over their link, and what each was answered. */
internal fun link(phone: Core, watch: Core): Pair<LinkSynced, LinkSynced> {
    // Each side's output is the other's input, as a channel's two ends.
    val (toWatch, watchReads) = pipe()
    val (toPhone, phoneReads) = pipe()
    var answered: Result<LinkSynced>? = null
    val other = thread {
        answered = runCatching { watch.device.syncOverLink(WatchLink.ChannelStreams(watchReads, toPhone), "Watch", "wearos") }
    }
    val asked = phone.device.syncOverLink(WatchLink.ChannelStreams(phoneReads, toWatch), "Phone", "android")
    other.join(30_000)
    return asked to answered!!.getOrThrow()
}

/**
 * A one-way pipe that any thread may write and read, as a channel's streams may be:
 * Java's own pipe breaks once the thread that last wrote has gone, and the core writes
 * from a pool.
 */
internal fun pipe(): Pair<OutputStream, InputStream> {
    val chunks = LinkedBlockingQueue<ByteArray>()
    val output = object : OutputStream() {
        override fun write(b: Int) = write(byteArrayOf(b.toByte()))
        override fun write(b: ByteArray, off: Int, len: Int) {
            chunks.put(b.copyOfRange(off, off + len))
        }
        override fun close() = chunks.put(ByteArray(0))
    }
    val input = object : InputStream() {
        private var current = ByteArray(0)
        private var at = 0
        private var ended = false
        override fun read(): Int {
            val one = ByteArray(1)
            return if (read(one, 0, 1) < 0) -1 else one[0].toInt() and 0xff
        }
        override fun read(b: ByteArray, off: Int, len: Int): Int {
            if (ended) return -1
            if (at == current.size) {
                current = chunks.take()
                at = 0
                if (current.isEmpty()) {
                    ended = true
                    return -1
                }
            }
            val n = minOf(len, current.size - at)
            current.copyInto(b, off, at, at + n)
            at += n
            return n
        }
    }
    return output to input
}
