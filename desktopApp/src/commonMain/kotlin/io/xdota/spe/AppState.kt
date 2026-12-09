package io.xdota.spe

import androidx.compose.runtime.*
import kotlinx.coroutines.*

class AppState(val backend: TransferBackend, private val picker: FilePicker, private val scope: CoroutineScope) {
    var snapshot by mutableStateOf(Snapshot()); private set
    var error by mutableStateOf<String?>(null)
    var notice by mutableStateOf<String?>(null)
    var settings by mutableStateOf(false)
    var selectedPeer by mutableStateOf<Peer?>(null); private set
    var shares by mutableStateOf<List<Share>>(emptyList()); private set
    var selectedShare by mutableStateOf<Share?>(null); private set
    var path by mutableStateOf(""); private set
    var entries by mutableStateOf<List<FileEntry>>(emptyList()); private set
    var selectedFiles by mutableStateOf<Set<String>>(emptySet())
    var pairing by mutableStateOf<Pair<String, Identity>?>(null)
    var pairingBusy by mutableStateOf(false); private set
    var browsing by mutableStateOf(false); private set
    private var navigation = 0

    fun action(block: suspend () -> Unit) = scope.launch {
        try { block() } catch (e: CancellationException) { throw e }
        catch (e: Exception) { error = e.message ?: "操作失败" }
    }

    suspend fun initialize() {
        try { backend.start() } catch (e: Exception) { error = "启动服务失败：${e.message}" }
        while (currentCoroutineContext().isActive) {
            try { snapshot = backend.snapshot() } catch (e: Exception) { error = e.message }
            delay(750)
        }
    }

    fun inspect(address: String) = action {
        require(address.isNotBlank()) { "请输入 IP:端口" }
        pairing = address.trim() to backend.inspect(address.trim())
    }

    fun confirmPair() = action {
        val target = pairing ?: return@action
        pairingBusy = true
        try {
            backend.pair(target.first, target.second.fingerprint)
            pairing = null
            notice = "配对成功，已保存可信设备"
            selectPeer(Peer(target.second, target.first))
        } catch (e: Exception) {
            pairing = null
            throw e
        } finally { pairingBusy = false }
    }

    fun selectDevice(device: Device) {
        val address = device.addresses.firstOrNull { !it.startsWith("[") } ?: device.addresses.firstOrNull()
        if (address == null) { error = "设备地址不可用"; return }
        val peer = snapshot.peers.find { it.identity.id == device.id }
        if (peer == null) inspect(address) else selectPeer(peer.copy(address = address))
    }

    fun selectPeer(peer: Peer) = action {
        val generation = ++navigation
        settings = false; selectedPeer = peer; selectedShare = null
        shares = emptyList(); entries = emptyList(); path = ""; selectedFiles = emptySet(); browsing = true
        try {
            if (peer.address.isNotEmpty()) backend.setAddress(peer.identity.id, peer.address)
            val next = backend.shares(peer.identity.id)
            if (generation == navigation) shares = next
        } finally { if (generation == navigation) browsing = false }
    }

    fun openShare(share: Share) { selectedShare = share; browse("") }

    fun browse(nextPath: String) = action {
        val peer = selectedPeer ?: return@action
        val share = selectedShare ?: return@action
        val generation = ++navigation
        browsing = true; selectedFiles = emptySet()
        try {
            val next = backend.list(peer.identity.id, share.id, nextPath)
            if (generation == navigation) { entries = next; path = nextPath }
        } finally { if (generation == navigation) browsing = false }
    }

    fun upload() = action {
        val peer = selectedPeer ?: return@action
        val share = selectedShare ?: return@action
        val directory = path
        for (file in picker.files()) {
            val remote = if (directory.isEmpty()) file.name else "$directory/${file.name}"
            backend.enqueue(TransferRequest(peer.identity.id, share.id, remote, file.path, "upload"))
        }
    }

    fun download() = action {
        val peer = selectedPeer ?: return@action
        val share = selectedShare ?: return@action
        val files = entries.filter { it.path in selectedFiles && !it.isDirectory }
        if (files.size == 1) {
            val file = files.single()
            val destination = picker.save(file.name) ?: return@action
            backend.enqueue(TransferRequest(peer.identity.id, share.id, file.path, destination, "download"))
        } else if (files.isNotEmpty()) {
            val directory = picker.folder() ?: return@action
            for (file in files) backend.enqueue(TransferRequest(peer.identity.id, share.id, file.path, picker.join(directory.path, file.name), "download"))
        }
    }

    fun addShare() = action {
        val directory = picker.folder() ?: return@action
        backend.addShare(directory.path, directory.name, false)
    }

    fun setAddress(peer: Peer, address: String) = action {
        backend.setAddress(peer.identity.id, address)
        selectPeer(peer.copy(address = address))
    }
}
