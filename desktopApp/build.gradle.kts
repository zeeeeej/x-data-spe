import org.jetbrains.compose.desktop.application.dsl.TargetFormat

plugins {
    kotlin("multiplatform")
    kotlin("plugin.serialization")
    id("org.jetbrains.kotlin.plugin.compose")
    id("org.jetbrains.compose")
}

val isWindows = System.getProperty("os.name").startsWith("Windows", ignoreCase = true)
if (isWindows) {
    require(System.getProperty("os.arch") in setOf("amd64", "x86_64")) {
        "The Windows desktop app must be built with an x64 JDK."
    }
}

val rustRelease = rootProject.layout.projectDirectory.dir("target/release")
val rustLibrary = rustRelease.file(if (isWindows) "x_dota_spe_ffi.dll" else "libx_dota_spe_ffi.dylib")
val executableSuffix = if (isWindows) ".exe" else ""
val cli = rustRelease.file("x-dota-spe$executableSuffix")
val bindgen = rustRelease.file("x-dota-spe-bindgen$executableSuffix")
val jnaResourcePrefix = if (isWindows) "win32-x86-64" else "darwin-aarch64"
val generatedBindings = layout.buildDirectory.dir("generated/uniffi")
val nativeResources = layout.buildDirectory.dir("generated/native")
val appVersion = providers.gradleProperty("xDotaAppVersion").get()
require(appVersion.matches(Regex("[1-9][0-9]*\\.[0-9]+\\.[0-9]+"))) { "Invalid xDotaAppVersion: $appVersion" }
val appInfoSources = layout.buildDirectory.dir("generated/appInfo")
val generateAppInfo by tasks.registering {
    inputs.property("appVersion", appVersion)
    outputs.dir(appInfoSources)
    doLast {
        val source = appInfoSources.get().file("io/xdota/spe/AppInfo.kt").asFile
        source.parentFile.mkdirs()
        source.writeText("package io.xdota.spe\n\nobject AppInfo { const val VERSION = \"$appVersion\" }\n")
    }
}

val localCargoHome = rootDir.resolve(".tools/cargo")
val localCargo = localCargoHome.resolve("bin/cargo$executableSuffix")
val useLocalCargo = !isWindows || localCargo.isFile
val pathVariable = System.getenv().keys.firstOrNull { it.equals("PATH", ignoreCase = isWindows) } ?: "PATH"
val rustEnvironment = if (useLocalCargo) {
    mapOf(
        "CARGO_HOME" to localCargoHome.absolutePath,
        "RUSTUP_HOME" to rootDir.resolve(".tools/rustup").absolutePath,
        pathVariable to listOfNotNull(localCargo.parent, System.getenv(pathVariable)).joinToString(File.pathSeparator),
    )
} else {
    emptyMap()
}

val buildRust by tasks.registering(Exec::class) {
    workingDir(rootDir)
    if (isWindows) {
        environment(rustEnvironment)
        commandLine(if (useLocalCargo) localCargo.absolutePath else "cargo.exe", "build", "--locked", "--release", "--workspace")
    } else {
        commandLine("bash", "scripts/rust.sh", "build", "--release", "--workspace")
        inputs.file(rootDir.resolve("scripts/rust.sh"))
    }
    inputs.files(
        fileTree(rootDir.resolve("crates")),
        rootDir.resolve("Cargo.toml"),
        rootDir.resolve("Cargo.lock"),
        rootDir.resolve("rust-toolchain.toml"),
        rootDir.resolve(".cargo/config.toml"),
    )
    outputs.files(rustLibrary, cli, bindgen)
}

val generateBindings by tasks.registering(Exec::class) {
    dependsOn(buildRust)
    workingDir(rootDir)
    doFirst { generatedBindings.get().asFile.mkdirs() }
    environment(rustEnvironment)
    commandLine(bindgen.asFile.absolutePath, "generate", "--no-format", "--library", rustLibrary.asFile.absolutePath,
        "--language", "kotlin", "--config", "crates/x-dota-spe-ffi/uniffi.toml", "--out-dir", generatedBindings.get().asFile.absolutePath)
    inputs.files(rustLibrary, bindgen)
    inputs.file(rootDir.resolve("crates/x-dota-spe-ffi/uniffi.toml"))
    outputs.dir(generatedBindings)
}

val copyNative by tasks.registering(Sync::class) {
    dependsOn(buildRust)
    into(nativeResources)
    into(jnaResourcePrefix) { from(rustLibrary) }
}

kotlin {
    jvm("desktop")
    jvmToolchain(17)
    sourceSets {
        commonMain { kotlin.srcDir(generateAppInfo) }
        commonMain.dependencies {
            implementation(compose.runtime)
            implementation(compose.foundation)
            implementation(compose.material3)
            implementation(compose.ui)
            implementation("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.10.2")
            implementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.8.1")
        }
        val desktopMain by getting {
            kotlin.srcDir(generatedBindings)
            resources.srcDir(nativeResources)
            dependencies {
                implementation(compose.desktop.currentOs)
                implementation("org.jetbrains.kotlinx:kotlinx-coroutines-swing:1.10.2")
                implementation("net.java.dev.jna:jna:5.17.0")
            }
        }
        commonTest.dependencies {
            implementation(kotlin("test"))
            implementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.10.2")
        }
    }
}

tasks.matching { it.name == "compileKotlinDesktop" }.configureEach { dependsOn(generateBindings) }
tasks.matching { it.name == "desktopProcessResources" }.configureEach { dependsOn(copyNative) }
tasks.withType<Test>().configureEach {
    systemProperty("x.dota.spe.cli", cli.asFile.absolutePath)
    systemProperty("x.dota.spe.testRoot", layout.buildDirectory.dir("native-test-data").get().asFile.absolutePath)
    val nativeTemp = layout.buildDirectory.dir("jna-tmp").get().asFile
    systemProperty("jna.tmpdir", nativeTemp.absolutePath)
    doFirst { nativeTemp.mkdirs() }
}

compose.desktop {
    application {
        mainClass = "io.xdota.spe.MainKt"
        nativeDistributions {
            targetFormats(if (isWindows) TargetFormat.Msi else TargetFormat.Dmg)
            packageName = "X-Dota SPE"
            // macOS installers require a strictly positive major version.
            packageVersion = appVersion
            // Build beside a running App without replacing its bundle.
            providers.gradleProperty("xDotaDistributionDir").orNull?.let {
                outputBaseDir.set(layout.buildDirectory.dir(it))
            }
            description = "X-Dota local network file transfer"
            vendor = "xpl"
            modules("java.net.http", "jdk.unsupported")
            windows {
                perUserInstall = true
                menu = true
                menuGroup = "X-Dota SPE"
                upgradeUuid = "ed18d656-eebe-4bab-9e04-f6ea75ef3a0a"
            }
            macOS {
                bundleID = "io.xdota.spe"
                infoPlist {
                    extraKeysRawXml = """
                        <key>NSLocalNetworkUsageDescription</key>
                        <string>X-Dota SPE uses your local network to discover paired devices and transfer shared files.</string>
                        <key>NSBonjourServices</key>
                        <array><string>_x-dota-spe._tcp</string></array>
                    """.trimIndent()
                }
            }
        }
    }
}
