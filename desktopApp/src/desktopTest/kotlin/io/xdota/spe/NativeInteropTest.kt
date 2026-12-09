package io.xdota.spe

import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import java.nio.file.Files
import java.nio.file.Path
import java.util.concurrent.TimeUnit
import kotlin.test.*

class NativeInteropTest {
    @Test
    fun realNativeLibraryPairsTransfersAndAcceptsCliClient(): Unit = runBlocking {
        val base = Path.of(System.getProperty("x.dota.spe.testRoot"))
        Files.createDirectories(base)
        val root = Files.createTempDirectory(base, "interop-")
        val a = DesktopBackend(root.resolve("a").toString(), "X-Dota native A")
        val b = DesktopBackend(root.resolve("b").toString(), "X-Dota native B")
        try {
            val shared = Files.createDirectory(root.resolve("shared"))
            val source = root.resolve("本机 file.bin")
            val payload = ByteArray(1024 * 1024 + 17) { (it % 251).toByte() }
            Files.write(source, payload)
            b.addShare(shared.toString(), "Native share", true)
            a.start()
            b.start()
            val receiver = b.snapshot()
            val address = "127.0.0.1:${receiver.port}"
            val pairing = async { a.pair(address, receiver.identity.fingerprint) }
            val pending = withTimeout(10_000) {
                var request: PendingPair? = null
                while (request == null) {
                    request = b.snapshot().pending.firstOrNull()
                    if (request == null) delay(50)
                }
                request
            }
            b.approve(pending.id, a.snapshot().identity.fingerprint)
            withTimeout(10_000) { pairing.await() }
            val sender = a.snapshot()
            a.refreshDiscovery()
            b.refreshDiscovery()
            assertEquals(sender.port, a.snapshot().port)
            assertEquals(receiver.port, b.snapshot().port)
            assertEquals(sender.identity, a.snapshot().identity)
            assertEquals(receiver.identity.id, a.snapshot().peers.single().identity.id)
            withTimeout(20_000) {
                while (a.snapshot().devices.none { it.id == receiver.identity.id && it.online }) delay(100)
            }
            val share = a.shares(receiver.identity.id).single()
            val upload = a.enqueue(TransferRequest(receiver.identity.id, share.id, "原生.bin", source.toString(), "upload"))
            awaitCompleted(a, upload)
            assertContentEquals(payload, Files.readAllBytes(shared.resolve("原生.bin")))

            val destination = root.resolve("download.bin")
            val download = a.enqueue(TransferRequest(receiver.identity.id, share.id, "原生.bin", destination.toString(), "download"))
            awaitCompleted(a, download)
            assertContentEquals(payload, Files.readAllBytes(destination))

            // A real standalone CLI uses A's identity while its native App service
            // remains running; B receives the file through the same protocol.
            val cliLog = root.resolve("cli.log")
            val process = ProcessBuilder(
                System.getProperty("x.dota.spe.cli"), "--profile", root.resolve("a").toString(), "--json",
                "upload", "--peer", receiver.identity.id, "--address", address, "--share", share.id,
                "--as", "cli-to-app.bin", source.toString(),
            ).redirectErrorStream(true).redirectOutput(cliLog.toFile()).start()
            try {
                assertTrue(process.waitFor(30, TimeUnit.SECONDS), "CLI transfer timed out")
                assertEquals(0, process.exitValue(), Files.readString(cliLog))
            } finally { if (process.isAlive) process.destroyForcibly() }
            assertContentEquals(payload, Files.readAllBytes(shared.resolve("cli-to-app.bin")))
            assertEquals(2, a.list(receiver.identity.id, share.id, "").size)

            b.unpair(a.snapshot().identity.id)
            assertFails { a.shares(receiver.identity.id) }
        } finally {
            a.stop()
            b.stop()
            root.toFile().deleteRecursively()
        }
    }

    private suspend fun awaitCompleted(backend: TransferBackend, id: String) = withTimeout(30_000) {
        while (true) {
            val task = backend.snapshot().tasks.first { it.id == id }
            assertNull(task.error, "Native transfer failed: ${task.error}")
            if (task.state == "completed") break
            delay(50)
        }
    }
}
