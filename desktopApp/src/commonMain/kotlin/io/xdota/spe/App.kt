package io.xdota.spe

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

private val Ink = Color(0xFF172B3A)
private val Muted = Color(0xFF657687)
private val Accent = Color(0xFF087F8C)
private val Backdrop = Color(0xFFF4F7F9)

@Composable
fun XDotaApp(state: AppState) {
    MaterialTheme(colorScheme = lightColorScheme(primary = Accent, background = Backdrop, surface = Color.White, onSurface = Ink)) {
        Row(Modifier.fillMaxSize().background(Backdrop)) {
            Sidebar(state)
            Column(Modifier.weight(1f).fillMaxHeight().padding(28.dp), verticalArrangement = Arrangement.spacedBy(18.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(if (state.settings) "本机共享与设置" else state.selectedPeer?.identity?.name ?: "你的设备，直接连接", fontSize = 26.sp, fontWeight = FontWeight.SemiBold)
                        Text(if (state.settings) "由你决定哪些目录可以被访问" else "局域网直传 · 配对后访问 · 文件完整性校验", color = Muted, fontSize = 13.sp)
                    }
                    Surface(color = Color(0xFFE5F3F0), shape = RoundedCornerShape(20.dp)) {
                        Text(if (state.snapshot.port != null) "●  服务已开启" else "○  服务未启动", color = Accent, modifier = Modifier.padding(horizontal = 14.dp, vertical = 8.dp), fontSize = 12.sp)
                    }
                }
                state.error?.let { message ->
                    Surface(color = Color(0xFFFFECE9), shape = RoundedCornerShape(10.dp)) {
                        Row(Modifier.fillMaxWidth().padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
                            SelectionContainer(Modifier.weight(1f)) { Text(message, color = Color(0xFFA63225), fontSize = 12.sp) }
                            TextButton(onClick = { state.error = null }) { Text("关闭") }
                        }
                    }
                }
                state.notice?.let { message ->
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(message, color = Accent, modifier = Modifier.weight(1f))
                        TextButton(onClick = { state.notice = null }) { Text("知道了") }
                    }
                }
                if (state.settings) Settings(state, Modifier.weight(1f)) else Browser(state, Modifier.weight(1f))
                Transfers(state)
            }
        }
        PairingDialog(state)
        PendingDialog(state)
        RemoveDeviceDialog(state)
    }
}

@Composable
private fun Sidebar(state: AppState) {
    var manualAddress by remember { mutableStateOf("") }
    Column(Modifier.width(250.dp).fillMaxHeight().background(Ink).padding(20.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
        Text("X-DOTA", color = Color.White, fontWeight = FontWeight.Bold, fontSize = 24.sp, letterSpacing = 3.sp)
        Text("SPE  /  局域网文件传输", color = Color(0xFF9DB3C4), fontSize = 12.sp)
        HorizontalDivider(color = Color(0xFF354957), modifier = Modifier.padding(vertical = 6.dp))
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text("设备", color = Color(0xFF9DB3C4), fontSize = 12.sp, modifier = Modifier.weight(1f))
            TextButton(onClick = { state.refreshDevices() }, enabled = !state.refreshingDevices && !state.removingDevice,
                colors = ButtonDefaults.textButtonColors(contentColor = Color(0xFF8FD9DF))) {
                Text(if (state.refreshingDevices) "搜索中…" else "刷新发现", fontSize = 12.sp)
            }
        }
        LazyColumn(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            items(state.snapshot.devices, key = { "discovered-${it.id}" }) { device ->
                DeviceRow(device.name, "${device.platform} · ${if (device.online) "在线" else "离线"} · ${if (device.trusted) "已配对" else "未配对"}", state.selectedPeer?.identity?.id == device.id,
                    onDelete = { state.deviceToRemove = DeviceToRemove(device.id, device.name, device.trusted) }) {
                    state.selectDevice(device)
                }
            }
            items(state.snapshot.peers.filter { p -> state.snapshot.devices.none { it.id == p.identity.id } }, key = { "saved-${it.identity.id}" }) { peer ->
                DeviceRow(peer.identity.name, "已配对 · 尚未发现", state.selectedPeer?.identity?.id == peer.identity.id,
                    onDelete = { state.deviceToRemove = DeviceToRemove(peer.identity.id, peer.identity.name, true) }) { state.selectPeer(peer) }
            }
            if (state.snapshot.devices.isEmpty() && state.snapshot.peers.isEmpty()) item {
                Text("正在寻找同网设备…\n请在另一台电脑打开\nX-Dota SPE 或 CLI 服务。", color = Color(0xFF9DB3C4), fontSize = 13.sp, lineHeight = 22.sp)
            }
        }
        state.snapshot.discoveryError?.let {
            Text("自动发现暂不可用，可使用 IP 连接。\n$it", color = Color(0xFFFFCC91), fontSize = 11.sp)
        }
        OutlinedTextField(value = manualAddress, onValueChange = { manualAddress = it }, label = { Text("IP:端口") }, singleLine = true,
            colors = OutlinedTextFieldDefaults.colors(focusedTextColor = Color.White, unfocusedTextColor = Color.White, focusedLabelColor = Color(0xFF8FD9DF), unfocusedLabelColor = Color(0xFF9DB3C4)), modifier = Modifier.fillMaxWidth())
        Button(onClick = { state.inspect(manualAddress) }, modifier = Modifier.fillMaxWidth(), enabled = manualAddress.isNotBlank()) { Text("手动连接") }
        OutlinedButton(onClick = { state.settings = !state.settings }, modifier = Modifier.fillMaxWidth()) { Text("本机共享与设置", color = Color.White) }
        Text(state.snapshot.identity.name, color = Color(0xFF9DB3C4), fontSize = 12.sp)
        state.snapshot.port?.let { Text("服务端口  $it", color = Color(0xFF9DB3C4), fontSize = 11.sp) }
        Text("版本 ${AppInfo.VERSION}", color = Color(0xFF9DB3C4), fontSize = 11.sp)
    }
}

@Composable
private fun DeviceRow(name: String, subtitle: String, selected: Boolean, onDelete: () -> Unit, onClick: () -> Unit) {
    Column(Modifier.fillMaxWidth().background(if (selected) Color(0xFF315365) else Color(0xFF223C4D), RoundedCornerShape(12.dp)).clickable(onClick = onClick).padding(14.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(name, color = Color.White, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            TextButton(onClick = onDelete, contentPadding = PaddingValues(horizontal = 8.dp),
                colors = ButtonDefaults.textButtonColors(contentColor = Color(0xFFAFC8D8))) { Text("删除", fontSize = 11.sp) }
        }
        Text(subtitle, color = Color(0xFFAFC8D8), fontSize = 11.sp, modifier = Modifier.padding(top = 5.dp))
    }
}

@Composable
private fun Browser(state: AppState, modifier: Modifier) {
    Surface(modifier.fillMaxWidth(), shape = RoundedCornerShape(16.dp), color = Color.White) {
        Column(Modifier.padding(20.dp)) {
            val peer = state.selectedPeer
            if (peer == null) {
                Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.Center, horizontalAlignment = Alignment.CenterHorizontally) {
                    Text("↔", fontSize = 64.sp, color = Accent)
                    Text("选择设备，开始传输", fontSize = 22.sp, fontWeight = FontWeight.Medium)
                    Text("只会显示对方主动共享的目录", color = Muted, modifier = Modifier.padding(top = 10.dp))
                    TextButton(onClick = { state.settings = true }) { Text("先设置我的共享目录") }
                }
                return@Column
            }
            var address by remember(peer.identity.id) { mutableStateOf(peer.address) }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(address, { address = it }, label = { Text("设备 IP:端口") }, singleLine = true, modifier = Modifier.weight(1f))
                TextButton(onClick = { state.setAddress(peer, address) }, enabled = address.isNotBlank()) { Text("连接 / 刷新") }
            }
            Row(Modifier.padding(vertical = 12.dp).horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                state.shares.forEach { share ->
                    FilterChip(selected = state.selectedShare?.id == share.id, onClick = { state.openShare(share) }, label = { Text("${share.name} · ${if (share.writable) "可上传" else "只读"}") })
                }
            }
            if (state.browsing) LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
            val share = state.selectedShare
            if (share == null) {
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    Text(if (state.shares.isEmpty()) "对方尚未共享目录，或尚未连接成功" else "选择上方共享目录以浏览文件", color = Muted)
                }
            } else {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TextButton(onClick = { state.browse(state.path.substringBeforeLast('/', "")) }, enabled = state.path.isNotEmpty() && !state.browsing) { Text("↑ 上一级") }
                    Text("${share.name}/${state.path}", color = Muted, fontSize = 13.sp, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    TextButton(onClick = { state.browse(state.path) }, enabled = !state.browsing) { Text("刷新") }
                    OutlinedButton(onClick = { state.upload() }, enabled = share.writable && !state.browsing) { Text("上传文件") }
                    Button(onClick = { state.download() }, enabled = state.selectedFiles.isNotEmpty() && !state.browsing) { Text("下载 (${state.selectedFiles.size})") }
                }
                Row(Modifier.fillMaxWidth().padding(top = 12.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                    val files = state.entries.filter { !it.isDirectory }.map { it.path }.toSet()
                    Checkbox(checked = files.isNotEmpty() && state.selectedFiles.containsAll(files), onCheckedChange = { state.selectedFiles = if (it) files else emptySet() })
                    Text("名称", Modifier.weight(1f), color = Muted, fontSize = 12.sp)
                    Text("大小", color = Muted, fontSize = 12.sp, modifier = Modifier.width(100.dp))
                }
                HorizontalDivider(color = Backdrop)
                LazyColumn(Modifier.weight(1f)) {
                    items(state.entries, key = { it.path }) { file ->
                        Row(Modifier.fillMaxWidth().clickable(enabled = !state.browsing) {
                            if (file.isDirectory) state.browse(file.path)
                            else state.selectedFiles = if (file.path in state.selectedFiles) state.selectedFiles - file.path else state.selectedFiles + file.path
                        }.padding(vertical = 5.dp), verticalAlignment = Alignment.CenterVertically) {
                            if (file.isDirectory) Text("▸", color = Accent, fontSize = 22.sp, modifier = Modifier.width(48.dp).padding(start = 18.dp))
                            else Checkbox(checked = file.path in state.selectedFiles, onCheckedChange = { checked -> state.selectedFiles = if (checked) state.selectedFiles + file.path else state.selectedFiles - file.path })
                            Text(file.name, Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis, fontSize = 14.sp)
                            Text(if (file.isDirectory) "文件夹" else formatBytes(file.size), Modifier.width(100.dp), color = Muted, fontSize = 12.sp)
                        }
                        HorizontalDivider(color = Backdrop)
                    }
                    if (state.entries.isEmpty() && !state.browsing) item { Text("此文件夹为空", color = Muted, modifier = Modifier.padding(24.dp)) }
                }
            }
        }
    }
}

@Composable
private fun Settings(state: AppState, modifier: Modifier) {
    Surface(modifier.fillMaxWidth(), shape = RoundedCornerShape(16.dp)) {
        LazyColumn(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            item {
                Text("本机身份", fontWeight = FontWeight.SemiBold)
                Text("首次配对时，请在另一台设备上核对完整指纹。", color = Muted, fontSize = 12.sp)
                SelectionContainer { Text(state.snapshot.identity.fingerprint.chunked(16).joinToString("\n"), color = Accent, fontSize = 13.sp, modifier = Modifier.padding(vertical = 10.dp)) }
            }
            item {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("共享目录", fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f))
                    Button(onClick = { state.addShare() }) { Text("添加文件夹") }
                }
                Text("新目录默认只读；开启“允许上传”后，可信设备可以添加文件。", color = Muted, fontSize = 12.sp)
            }
            items(state.snapshot.shares, key = { it.id }) { share ->
                Row(Modifier.fillMaxWidth().background(Backdrop, RoundedCornerShape(10.dp)).padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) { Text(share.name); Text(share.path, color = Muted, fontSize = 11.sp) }
                    Text("允许上传", fontSize = 12.sp)
                    Switch(share.writable, { writable -> state.action { state.backend.setShareWritable(share.id, writable) } })
                    TextButton(onClick = { state.action { state.backend.removeShare(share.id) } }) { Text("移除") }
                }
            }
            if (state.snapshot.shares.isEmpty()) item { Text("尚未共享目录，其他设备无法浏览本机文件。", color = Muted, fontSize = 13.sp) }
            item { HorizontalDivider(); Text("可信设备", fontWeight = FontWeight.SemiBold, modifier = Modifier.padding(top = 12.dp)) }
            items(state.snapshot.peers, key = { it.identity.id }) { peer ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) { Text(peer.identity.name); Text(peer.identity.platform, color = Muted, fontSize = 12.sp) }
                    TextButton(onClick = { state.deviceToRemove = DeviceToRemove(peer.identity.id, peer.identity.name, true) }) { Text("删除设备") }
                }
            }
            item {
                Text("X-Dota SPE · 版本 ${AppInfo.VERSION}", fontWeight = FontWeight.SemiBold)
                Text("关闭窗口后继续在系统托盘或菜单栏运行。通过菜单中的“退出”停止共享和传输。", color = Muted, fontSize = 12.sp)
            }
        }
    }
}

@Composable
private fun RemoveDeviceDialog(state: AppState) {
    val target = state.deviceToRemove ?: return
    AlertDialog(
        onDismissRequest = { if (!state.removingDevice) state.deviceToRemove = null },
        title = { Text("删除 ${target.name}？") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(if (target.paired) "将从本机设备列表移除，解除本机对该设备的信任，并取消发往它的传输任务。再次连接需要重新配对。" else "将从当前设备列表移除。")
                Text("对方的文件不会被删除。手动刷新发现或重启 App 后，在线设备可能再次出现。", color = Muted, fontSize = 13.sp)
            }
        },
        confirmButton = {
            Button(onClick = { state.removeDevice() }, enabled = !state.removingDevice && !state.refreshingDevices) {
                Text(if (state.removingDevice) "正在删除…" else "删除设备")
            }
        },
        dismissButton = { TextButton(onClick = { state.deviceToRemove = null }, enabled = !state.removingDevice) { Text("取消") } },
    )
}

@Composable
private fun Transfers(state: AppState) {
    Surface(Modifier.fillMaxWidth().heightIn(min = 85.dp, max = 230.dp), shape = RoundedCornerShape(16.dp)) {
        Column(Modifier.padding(16.dp)) {
            Row { Text("传输任务", fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(1f)); Text("最多 2 个同时传输", fontSize = 11.sp, color = Muted) }
            if (state.snapshot.tasks.isEmpty()) Text("上传或下载的文件将显示在这里", color = Muted, fontSize = 12.sp, modifier = Modifier.padding(top = 12.dp))
            LazyColumn(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                items(state.snapshot.tasks, key = { it.id }) { task ->
                    Row(Modifier.padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text("${if (task.request.direction == "upload") "↑" else "↓"}  ${task.request.remotePath}", fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            val label = when (task.state) { "queued" -> "排队中"; "hashing" -> "计算校验值"; "transferring" -> "传输中"; "verifying" -> "等待对端校验与保存"; "completed" -> "已完成"; "failed" -> "失败"; "cancelled" -> "已取消"; else -> task.state }
                            SelectionContainer {
                                Text(task.error ?: "$label · ${formatBytes(task.transferred)} / ${formatBytes(task.total)} · ${formatBytes(task.bytesPerSecond)}/s", fontSize = 11.sp, color = if (task.error == null) Muted else Color(0xFFAF392C), maxLines = if (task.error == null) 2 else Int.MAX_VALUE)
                            }
                            LinearProgressIndicator(progress = { if (task.state == "completed") 1f else if (task.total > 0) (task.transferred.toDouble() / task.total).toFloat().coerceIn(0f, 1f) else 0f }, modifier = Modifier.fillMaxWidth().padding(top = 5.dp))
                        }
                        if (task.state in listOf("queued", "hashing", "transferring", "verifying")) TextButton(onClick = { state.action { state.backend.cancel(task.id) } }) { Text("取消") }
                        if (task.state in listOf("failed", "cancelled")) TextButton(onClick = { state.action { state.backend.retry(task.id) } }) { Text("重试") }
                    }
                }
            }
        }
    }
}

@Composable
private fun PairingDialog(state: AppState) {
    val pair = state.pairing ?: return
    var confirmed by remember(pair) { mutableStateOf(false) }
    AlertDialog(onDismissRequest = { if (!state.pairingBusy) state.pairing = null },
        title = { Text("配对 ${pair.second.name}") },
        text = { Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text("在对端“本机共享与设置”或 CLI identity 中核对以下完整指纹。")
            SelectionContainer { Text(pair.second.fingerprint.chunked(16).joinToString("\n"), color = Accent) }
            Text("本机指纹（供对端核对）", fontSize = 12.sp)
            SelectionContainer { Text(state.snapshot.identity.fingerprint.chunked(16).joinToString("\n"), fontSize = 12.sp) }
            Row(verticalAlignment = Alignment.CenterVertically) { Checkbox(confirmed, { confirmed = it }, enabled = !state.pairingBusy); Text("已在对端核对完整指纹", fontSize = 13.sp) }
            if (state.pairingBusy) { LinearProgressIndicator(Modifier.fillMaxWidth()); Text("等待对端确认，最多 125 秒…", fontSize = 12.sp) }
        } },
        confirmButton = { Button(onClick = { state.confirmPair() }, enabled = confirmed && !state.pairingBusy) { Text("请求配对") } },
        dismissButton = { TextButton(onClick = { state.pairing = null }, enabled = !state.pairingBusy) { Text("取消") } })
}

@Composable
private fun PendingDialog(state: AppState) {
    val pending = state.snapshot.pending.firstOrNull() ?: return
    var confirmed by remember(pending.id) { mutableStateOf(false) }
    AlertDialog(onDismissRequest = {}, title = { Text("${pending.identity.name} 请求配对") },
        text = { Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text("核对请求设备上显示的完整指纹。允许后，对方可以访问你共享的目录。")
            SelectionContainer { Text(pending.identity.fingerprint.chunked(16).joinToString("\n"), color = Accent) }
            Row(verticalAlignment = Alignment.CenterVertically) { Checkbox(confirmed, { confirmed = it }); Text("已在请求设备上核对完整指纹", fontSize = 13.sp) }
        } },
        confirmButton = { Button(onClick = { state.action { state.backend.approve(pending.id, pending.identity.fingerprint) } }, enabled = confirmed) { Text("允许并记住") } },
        dismissButton = { TextButton(onClick = { state.action { state.backend.reject(pending.id) } }) { Text("拒绝") } })
}
