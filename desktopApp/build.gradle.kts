import org.jetbrains.compose.desktop.application.dsl.TargetFormat

plugins {
    kotlin("multiplatform")
    kotlin("plugin.serialization")
    id("org.jetbrains.kotlin.plugin.compose")
    id("org.jetbrains.compose")
}

val rustLibrary = rootProject.layout.projectDirectory.file("target/release/libx_dota_spe_ffi.dylib")
val generatedBindings = layout.buildDirectory.dir("generated/uniffi")
val nativeResources = layout.buildDirectory.dir("generated/native")

val buildRust by tasks.registering(Exec::class) {
    workingDir(rootDir)
    commandLine("bash", "scripts/rust.sh", "build", "--release", "--workspace")
    inputs.files(fileTree(rootDir.resolve("crates")), rootDir.resolve("Cargo.toml"), rootDir.resolve("Cargo.lock"))
    outputs.file(rustLibrary)
    outputs.file(rootDir.resolve("target/release/x-dota-spe"))
    outputs.file(rootDir.resolve("target/release/x-dota-spe-bindgen"))
}

val generateBindings by tasks.registering(Exec::class) {
    dependsOn(buildRust)
    workingDir(rootDir)
    doFirst { generatedBindings.get().asFile.mkdirs() }
    environment("CARGO_HOME", rootDir.resolve(".tools/cargo").absolutePath)
    environment("RUSTUP_HOME", rootDir.resolve(".tools/rustup").absolutePath)
    environment("PATH", "${rootDir.resolve(".tools/cargo/bin").absolutePath}:${System.getenv("PATH")}")
    commandLine("target/release/x-dota-spe-bindgen", "generate", "--no-format", "--library", rustLibrary.asFile.absolutePath,
        "--language", "kotlin", "--config", "crates/x-dota-spe-ffi/uniffi.toml", "--out-dir", generatedBindings.get().asFile.absolutePath)
    inputs.file(rustLibrary)
    inputs.file(rootDir.resolve("crates/x-dota-spe-ffi/uniffi.toml"))
    inputs.file(rootDir.resolve("scripts/rust.sh"))
    outputs.dir(generatedBindings)
}

val copyNative by tasks.registering(Copy::class) {
    dependsOn(buildRust)
    from(rustLibrary)
    into(nativeResources.map { it.dir("darwin-aarch64") })
}

kotlin {
    jvm("desktop")
    jvmToolchain(17)
    sourceSets {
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
    systemProperty("x.dota.spe.cli", rootDir.resolve("target/release/x-dota-spe").absolutePath)
    systemProperty("x.dota.spe.testRoot", layout.buildDirectory.dir("native-test-data").get().asFile.absolutePath)
    val nativeTemp = layout.buildDirectory.dir("jna-tmp").get().asFile
    systemProperty("jna.tmpdir", nativeTemp.absolutePath)
    doFirst { nativeTemp.mkdirs() }
}

compose.desktop {
    application {
        mainClass = "io.xdota.spe.MainKt"
        nativeDistributions {
            targetFormats(TargetFormat.Dmg)
            packageName = "X-Dota SPE"
            // macOS installers require a strictly positive major version.
            packageVersion = "1.0.0"
            description = "X-Dota local network file transfer"
            vendor = "xpl"
            modules("java.net.http", "jdk.unsupported")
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
