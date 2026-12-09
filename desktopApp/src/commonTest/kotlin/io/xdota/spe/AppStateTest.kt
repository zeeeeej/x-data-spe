package io.xdota.spe

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.encodeToString
import kotlin.test.*

@OptIn(ExperimentalCoroutinesApi::class)
class AppStateTest {
    @Test
    fun removingSelectedPeerRevokesTrustAndIgnoresLateBrowseResponse() = runTest {
        val response = CompletableDeferred<List<Share>>()
        val peer = Peer(Identity(id = "a", name = "A"), "a.local:1234")
        val backend = FakeBackend().apply {
            currentSnapshot = Snapshot(peers = listOf(peer), devices = listOf(device("a", trusted = true)))
            shareResponse = { response.await() }
        }
        val state = AppState(backend, FakePicker(), this)
        backgroundScope.launch { state.initialize() }
        state.selectPeer(peer)
        runCurrent()
        state.deviceToRemove = DeviceToRemove("a", "A", true)
        state.removeDevice()
        runCurrent()
        response.complete(listOf(Share("root", "Root", true)))
        runCurrent()
        assertEquals(listOf("a"), backend.unpaired)
        assertNull(state.selectedPeer)
        assertNull(state.selectedShare)
        assertTrue(state.shares.isEmpty())
        assertTrue(state.snapshot.peers.isEmpty())
        assertTrue(state.snapshot.devices.isEmpty())
        assertFalse(state.browsing)
        assertFalse(state.removingDevice)
        assertNull(state.deviceToRemove)
    }

    @Test
    fun deletedDeviceStaysHiddenAcrossPollingUntilManualRefresh() = runTest {
        val backend = FakeBackend().apply { currentSnapshot = Snapshot(devices = listOf(device("a"))) }
        val state = AppState(backend, FakePicker(), this)
        backgroundScope.launch { state.initialize() }
        runCurrent()
        state.deviceToRemove = DeviceToRemove("a", "A", false)
        state.removeDevice()
        runCurrent()
        advanceTimeBy(750)
        runCurrent()
        assertTrue(state.snapshot.devices.isEmpty())
        state.refreshDevices()
        runCurrent()
        assertEquals(1, backend.refreshCalls)
        assertEquals(listOf("a"), state.snapshot.devices.map { it.id })
        assertFalse(state.refreshingDevices)
    }

    @Test
    fun snapshotStartedBeforeDeletionCannotRestoreRemovedPeer() = runTest {
        val peer = Peer(Identity(id = "a"), "a.local:1234")
        val backend = FakeBackend().apply { currentSnapshot = Snapshot(peers = listOf(peer)) }
        val state = AppState(backend, FakePicker(), this)
        backgroundScope.launch { state.initialize() }
        runCurrent()
        val response = CompletableDeferred<Snapshot>()
        val old = backend.currentSnapshot
        backend.snapshotResponse = { response.await() }
        advanceTimeBy(750)
        runCurrent()
        state.deviceToRemove = DeviceToRemove("a", "A", true)
        state.removeDevice()
        runCurrent()
        response.complete(old)
        runCurrent()
        assertTrue(state.snapshot.peers.isEmpty())
    }

    @Test
    fun failedRemovalKeepsDeviceAndSelection() = runTest {
        val peer = Peer(Identity(id = "a"), "a.local:1234")
        val backend = FakeBackend().apply {
            currentSnapshot = Snapshot(peers = listOf(peer))
            unpairFailure = IllegalStateException("Cannot save trust")
        }
        val state = AppState(backend, FakePicker(), this)
        backgroundScope.launch { state.initialize() }
        state.selectPeer(peer)
        runCurrent()
        state.deviceToRemove = DeviceToRemove("a", "A", true)
        state.removeDevice()
        runCurrent()
        assertEquals(peer, state.selectedPeer)
        assertEquals(listOf(peer), state.snapshot.peers)
        assertFalse(state.removingDevice)
        assertEquals("Cannot save trust", state.error)
    }

    @Test
    fun refreshFailureCanBeRetriedAndConcurrentRefreshIsIgnored() = runTest {
        val response = CompletableDeferred<Unit>()
        val backend = FakeBackend().apply { refreshResponse = { response.await() } }
        val state = AppState(backend, FakePicker(), this)
        state.refreshDevices()
        runCurrent()
        assertTrue(state.refreshingDevices)
        state.refreshDevices()
        runCurrent()
        assertEquals(1, backend.refreshCalls)
        response.completeExceptionally(IllegalStateException("mDNS unavailable"))
        runCurrent()
        assertEquals("mDNS unavailable", state.error)
        assertFalse(state.refreshingDevices)
        backend.refreshResponse = {}
        state.refreshDevices()
        runCurrent()
        assertEquals(2, backend.refreshCalls)
        assertFalse(state.refreshingDevices)
        assertNull(state.error)
    }

    @Test
    fun delayedDeviceResponseCannotReplaceNewSelection() = runTest {
        val oldResponse = CompletableDeferred<List<Share>>()
        val backend = FakeBackend().apply {
            shareResponse = { peer -> if (peer == "a") oldResponse.await() else listOf(Share("b-root", "B", false)) }
        }
        val state = AppState(backend, FakePicker(), this)
        state.selectPeer(Peer(Identity(id = "a"), "a.local:1234"))
        runCurrent()
        state.selectPeer(Peer(Identity(id = "b"), "b.local:1234"))
        runCurrent()
        oldResponse.complete(listOf(Share("a-root", "A", true)))
        runCurrent()
        assertEquals("b", state.selectedPeer?.identity?.id)
        assertEquals(listOf("b-root"), state.shares.map { it.id })
        assertFalse(state.browsing)
    }

    @Test
    fun uploadKeepsItsOriginalDestinationWhileFilePickerIsOpen() = runTest {
        val picked = CompletableDeferred<List<PickedFile>>()
        val backend = FakeBackend()
        val state = AppState(backend, FakePicker(picked), this)
        state.selectPeer(Peer(Identity(id = "a"), "a.local:1234"))
        runCurrent()
        state.openShare(Share("a-root", "A", true))
        runCurrent()
        state.browse("documents")
        runCurrent()
        state.upload()
        runCurrent()
        state.selectPeer(Peer(Identity(id = "b"), "b.local:1234"))
        runCurrent()
        picked.complete(listOf(PickedFile("/local/资料.txt", "资料.txt")))
        runCurrent()
        assertEquals(TransferRequest("a", "a-root", "documents/资料.txt", "/local/资料.txt", "upload"), backend.queued.single())
    }

    @Test
    fun wireModelsHandleU64SizedFilesAndIgnorePrivateProtocolDetails() {
        val task: TransferTask = wireJson.decodeFromString("""{
          "id":"task", "request":{"peer_id":"p","share_id":"s","remote_path":"a.bin","local_path":"/tmp/a.bin","direction":"download"},
          "state":"transferring","transferred":4294967313,"total":8589934592,"bytes_per_second":1000000,"error":null,"future_field":true
        }""")
        assertEquals(4294967313L, task.transferred)
        assertEquals("a.bin", task.request.remotePath)
        assertTrue(wireJson.encodeToString(task.request).contains("\"peer_id\""))
        assertEquals("4.0 GB", formatBytes(4294967313L))
    }
}

private fun device(id: String, trusted: Boolean = false) = Device(id, id.uppercase(), "test", fingerprint = id, trusted = trusted, online = true)

private class FakePicker(private val picked: CompletableDeferred<List<PickedFile>> = CompletableDeferred(emptyList())) : FilePicker {
    override suspend fun files() = picked.await()
    override suspend fun folder(): PickedFile? = null
    override suspend fun save(name: String): String? = null
    override fun join(directory: String, name: String) = "$directory/$name"
}

private class FakeBackend : TransferBackend {
    var currentSnapshot = Snapshot()
    var snapshotResponse: suspend () -> Snapshot = { currentSnapshot }
    var refreshResponse: suspend () -> Unit = {}
    var refreshCalls = 0
    var unpairFailure: Exception? = null
    val unpaired = mutableListOf<String>()
    var shareResponse: suspend (String) -> List<Share> = { emptyList() }
    val queued = mutableListOf<TransferRequest>()
    override suspend fun start() {}
    override suspend fun stop() {}
    override suspend fun snapshot() = snapshotResponse()
    override suspend fun refreshDiscovery() { refreshCalls++; refreshResponse() }
    override suspend fun inspect(address: String) = error("unused")
    override suspend fun pair(address: String, fingerprint: String) = error("unused")
    override suspend fun approve(request: String, fingerprint: String) = error("unused")
    override suspend fun reject(request: String) = error("unused")
    override suspend fun unpair(peer: String) {
        unpairFailure?.let { throw it }
        unpaired += peer
        currentSnapshot = currentSnapshot.copy(peers = currentSnapshot.peers.filterNot { it.identity.id == peer })
    }
    override suspend fun setAddress(peer: String, address: String) {}
    override suspend fun addShare(path: String, name: String, writable: Boolean) = error("unused")
    override suspend fun removeShare(id: String) = error("unused")
    override suspend fun setShareWritable(id: String, writable: Boolean) = error("unused")
    override suspend fun shares(peer: String) = shareResponse(peer)
    override suspend fun list(peer: String, share: String, path: String) = emptyList<FileEntry>()
    override suspend fun enqueue(request: TransferRequest): String { queued += request; return "task" }
    override suspend fun cancel(task: String) = error("unused")
    override suspend fun retry(task: String) = error("unused")
}
