package io.xdota.spe

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

val wireJson = Json { ignoreUnknownKeys = true }

@Serializable data class Identity(
    val id: String = "", val name: String = "", val platform: String = "", val fingerprint: String = "",
    @SerialName("protocol_version") val protocolVersion: Int = 1,
)
@Serializable data class Device(
    val id: String, val name: String, val platform: String, val addresses: List<String> = emptyList(),
    val fingerprint: String, val trusted: Boolean = false, val online: Boolean = false,
    @SerialName("protocol_version") val protocolVersion: Int = 1,
)
@Serializable data class Share(val id: String, val name: String, val writable: Boolean)
@Serializable data class LocalShare(val id: String, val name: String, val writable: Boolean, val path: String)
@Serializable data class Peer(val identity: Identity, val address: String)
@Serializable data class PendingPair(val id: String, val identity: Identity)
@Serializable data class FileEntry(
    val name: String, val path: String,
    @SerialName("is_directory") val isDirectory: Boolean,
    val size: Long, @SerialName("modified_seconds") val modifiedSeconds: Long,
)
@Serializable data class TransferRequest(
    @SerialName("peer_id") val peerId: String,
    @SerialName("share_id") val shareId: String,
    @SerialName("remote_path") val remotePath: String,
    @SerialName("local_path") val localPath: String,
    val direction: String,
)
@Serializable data class TransferTask(
    val id: String, val request: TransferRequest, val state: String,
    val transferred: Long, val total: Long,
    @SerialName("bytes_per_second") val bytesPerSecond: Long,
    val error: String? = null,
)
@Serializable data class Snapshot(
    val identity: Identity = Identity(), val shares: List<LocalShare> = emptyList(),
    val peers: List<Peer> = emptyList(), val pending: List<PendingPair> = emptyList(),
    val devices: List<Device> = emptyList(), val tasks: List<TransferTask> = emptyList(),
    val port: Int? = null, @SerialName("discovery_error") val discoveryError: String? = null,
)

interface TransferBackend {
    suspend fun start()
    suspend fun stop()
    suspend fun refreshDiscovery()
    suspend fun snapshot(): Snapshot
    suspend fun inspect(address: String): Identity
    suspend fun pair(address: String, fingerprint: String)
    suspend fun approve(request: String, fingerprint: String)
    suspend fun reject(request: String)
    suspend fun unpair(peer: String)
    suspend fun setAddress(peer: String, address: String)
    suspend fun addShare(path: String, name: String, writable: Boolean)
    suspend fun removeShare(id: String)
    suspend fun setShareWritable(id: String, writable: Boolean)
    suspend fun shares(peer: String): List<Share>
    suspend fun list(peer: String, share: String, path: String): List<FileEntry>
    suspend fun enqueue(request: TransferRequest): String
    suspend fun cancel(task: String)
    suspend fun retry(task: String)
}

data class PickedFile(val path: String, val name: String)
interface FilePicker {
    suspend fun files(): List<PickedFile>
    suspend fun folder(): PickedFile?
    suspend fun save(name: String): String?
    fun join(directory: String, name: String): String
}

fun formatBytes(value: Long): String {
    val units = listOf("B", "KB", "MB", "GB", "TB")
    var size = value.toDouble()
    var unit = 0
    while (size >= 1024 && unit < units.lastIndex) { size /= 1024; unit++ }
    val rounded = (size * 10).toLong() / 10.0
    return if (unit == 0) "$value B" else "$rounded ${units[unit]}"
}
