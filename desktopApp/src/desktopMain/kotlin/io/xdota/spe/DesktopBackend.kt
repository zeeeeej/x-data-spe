package io.xdota.spe

import io.xdota.spe.bindings.SpeEngine
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.encodeToString
import java.awt.FileDialog
import java.awt.Frame
import java.io.File
import javax.swing.JFileChooser

class DesktopBackend(profile: String, name: String) : TransferBackend {
    private val native = SpeEngine(profile, name)
    private suspend fun <T> io(block: () -> T): T = withContext(Dispatchers.IO) { block() }
    override suspend fun start() { io { native.start("0.0.0.0:0") } }
    override suspend fun stop() { io { native.stop() } }
    override suspend fun refreshDiscovery() { io { native.refreshDiscovery() } }
    override suspend fun snapshot(): Snapshot = io { wireJson.decodeFromString(native.snapshot()) }
    override suspend fun inspect(address: String): Identity = io { wireJson.decodeFromString(native.inspect(address)) }
    override suspend fun pair(address: String, fingerprint: String) { io { native.pair(address, fingerprint) } }
    override suspend fun approve(request: String, fingerprint: String) { io { native.approve(request, fingerprint) } }
    override suspend fun reject(request: String) { io { native.reject(request) } }
    override suspend fun unpair(peer: String) { io { native.unpair(peer) } }
    override suspend fun setAddress(peer: String, address: String) { io { native.setAddress(peer, address) } }
    override suspend fun addShare(path: String, name: String, writable: Boolean) { io { native.addShare(path, name, writable) } }
    override suspend fun removeShare(id: String) { io { native.removeShare(id) } }
    override suspend fun setShareWritable(id: String, writable: Boolean) { io { native.setShareWritable(id, writable) } }
    override suspend fun shares(peer: String): List<Share> = io { wireJson.decodeFromString(native.shares(peer)) }
    override suspend fun list(peer: String, share: String, path: String): List<FileEntry> = io { wireJson.decodeFromString(native.listFiles(peer, share, path)) }
    override suspend fun enqueue(request: TransferRequest): String = io { native.enqueue(wireJson.encodeToString(request)) }
    override suspend fun cancel(task: String) { io { native.cancel(task) } }
    override suspend fun retry(task: String) { io { native.retry(task) } }
}

class DesktopFilePicker : FilePicker {
    override suspend fun files(): List<PickedFile> = withContext(Dispatchers.Main) {
        val dialog = FileDialog(null as Frame?, "选择上传文件", FileDialog.LOAD)
        try {
            dialog.isMultipleMode = true; dialog.isVisible = true
            dialog.files.filter { it.isFile }.map { PickedFile(it.absolutePath, it.name) }
        } finally { dialog.dispose() }
    }
    override suspend fun folder(): PickedFile? = withContext(Dispatchers.Main) {
        val chooser = JFileChooser().apply { fileSelectionMode = JFileChooser.DIRECTORIES_ONLY; dialogTitle = "选择文件夹" }
        if (chooser.showOpenDialog(null) == JFileChooser.APPROVE_OPTION) chooser.selectedFile.let { PickedFile(it.absolutePath, it.name) } else null
    }
    override suspend fun save(name: String): String? = withContext(Dispatchers.Main) {
        val dialog = FileDialog(null as Frame?, "下载到（已有文件不会覆盖）", FileDialog.SAVE)
        try { dialog.file = name; dialog.isVisible = true; dialog.file?.let { File(dialog.directory, it).absolutePath } }
        finally { dialog.dispose() }
    }
    override fun join(directory: String, name: String): String = File(directory, name).absolutePath
}
