package io.xdota.spe

import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.*
import kotlinx.coroutines.launch
import java.awt.SystemTray

fun main(args: Array<String>) = application {
    val scope = rememberCoroutineScope()
    val windows = remember { System.getProperty("os.name").startsWith("Windows", ignoreCase = true) }
    var visible by remember { mutableStateOf(true) }
    var startupError by remember { mutableStateOf<String?>(null) }
    val backend = remember {
        runCatching {
            val index = args.indexOf("--profile")
            val profile = if (index >= 0) args.getOrNull(index + 1).orEmpty() else System.getenv("X_DOTA_SPE_PROFILE").orEmpty()
            val deviceType = if (windows) "Windows 电脑" else "Mac"
            val name = System.getenv("X_DOTA_SPE_NAME") ?: "${System.getProperty("user.name")} 的 $deviceType"
            DesktopBackend(profile, name)
        }.onFailure { startupError = it.message ?: it.toString() }.getOrNull()
    }
    val state = remember(backend) { backend?.let { AppState(it, DesktopFilePicker(), scope) } }
    LaunchedEffect(state) { state?.initialize() }
    fun quit() { scope.launch { backend?.stop(); exitApplication() } }
    val traySupported = remember { SystemTray.isSupported() }
    val icon = remember {
        object : Painter() {
            override val intrinsicSize = Size(24f, 24f)
            override fun DrawScope.onDraw() {
                val color = Color(0xFF138F9C)
                drawLine(color, Offset(3f, 8f), Offset(21f, 8f), 3f)
                drawLine(color, Offset(16f, 3f), Offset(21f, 8f), 3f)
                drawLine(color, Offset(3f, 16f), Offset(21f, 16f), 3f)
                drawLine(color, Offset(3f, 16f), Offset(8f, 21f), 3f)
            }
        }
    }
    if (traySupported) Tray(icon, tooltip = "X-Dota SPE", onAction = { visible = true }, menu = {
        Item("打开 X-Dota SPE", onClick = { visible = true })
        Separator()
        Item("退出并停止共享", onClick = { quit() })
    })
    Window(onCloseRequest = {
        if (traySupported) visible = false
        else {
            val tray = if (windows) "系统托盘" else "系统菜单栏"
            state?.error = "$tray 不可用。请使用应用菜单中的“退出”停止服务。"
        }
    }, visible = visible, title = "X-Dota SPE", state = rememberWindowState(width = 1180.dp, height = 800.dp)) {
        LaunchedEffect(Unit) { window.minimumSize = java.awt.Dimension(980, 680) }
        MenuBar { Menu("X-Dota SPE") { Item("本机共享与设置", onClick = { state?.settings = true }); Separator(); Item("退出并停止共享", onClick = { quit() }) } }
        if (state != null) XDotaApp(state)
        else MaterialTheme {
            Column(Modifier.fillMaxSize().padding(32.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
                Text("X-Dota SPE 启动失败", style = MaterialTheme.typography.headlineMedium)
                Text(startupError ?: "无法加载传输核心")
                Button(onClick = { quit() }) { Text("退出") }
            }
        }
    }
}
