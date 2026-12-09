param(
    [string]$JavaHome = $env:JAVA_HOME,
    [string]$MingwBin,
    [string]$WixBin = $env:WIX_PATH,
    [string]$GradleBin = $env:X_DOTA_GRADLE_BIN
)

$ErrorActionPreference = 'Stop'
if ([Environment]::OSVersion.Platform -ne 'Win32NT' -or
    [System.Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture -ne 'X64') {
    throw 'Run this script on Windows x64 from an x64 PowerShell process.'
}

$projectRoot = Split-Path -Parent $PSScriptRoot
$toolsDir = Join-Path $projectRoot '.tools'
$savedEnvironment = @{}
foreach ($name in @('JAVA_HOME', 'Path', 'WIX_PATH', 'CARGO_HOME', 'RUSTUP_HOME', 'GRADLE_USER_HOME', 'GRADLE_RO_DEP_CACHE')) {
    $savedEnvironment[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
}

Push-Location $projectRoot
try {
    if (-not $JavaHome -or -not (Test-Path -LiteralPath (Join-Path $JavaHome 'bin\jpackage.exe') -PathType Leaf)) {
        throw 'Point -JavaHome or JAVA_HOME to an x64 JDK 17 with jpackage.'
    }
    $env:JAVA_HOME = (Resolve-Path -LiteralPath $JavaHome).ProviderPath
    $jpackageVersion = & (Join-Path $env:JAVA_HOME 'bin\jpackage.exe') --version
    if ($LASTEXITCODE -ne 0 -or $jpackageVersion -notmatch '^17(\.|$)') {
        throw 'An x64 JDK 17 is required.'
    }
    if ($MingwBin) {
        $env:Path = (Resolve-Path -LiteralPath $MingwBin).ProviderPath + ';' + $env:Path
    }
    if (-not $WixBin) {
        $candle = Get-Command candle.exe -CommandType Application -ErrorAction SilentlyContinue
        if ($candle) { $WixBin = Split-Path -Parent $candle.Source }
    }
    if (-not $WixBin -or
        -not (Test-Path -LiteralPath (Join-Path $WixBin 'candle.exe') -PathType Leaf) -or
        -not (Test-Path -LiteralPath (Join-Path $WixBin 'light.exe') -PathType Leaf)) {
        throw 'Add WiX Toolset 3 to PATH or supply -WixBin.'
    }
    $env:WIX_PATH = (Resolve-Path -LiteralPath $WixBin).ProviderPath

    $localCargoHome = Join-Path $toolsDir 'cargo'
    $cargo = Join-Path $localCargoHome 'bin\cargo.exe'
    if (Test-Path -LiteralPath $cargo -PathType Leaf) {
        $env:CARGO_HOME = $localCargoHome
        $env:RUSTUP_HOME = Join-Path $toolsDir 'rustup'
        $env:Path = (Split-Path -Parent $cargo) + ';' + $env:Path
    } else {
        $cargo = (Get-Command cargo.exe -CommandType Application -ErrorAction Stop).Source
    }

    $gradleVersion = '8.13'
    $localGradle = Join-Path $toolsDir "gradle-$gradleVersion\bin\gradle.bat"
    if (-not $GradleBin -and (Test-Path -LiteralPath $localGradle -PathType Leaf)) {
        $GradleBin = $localGradle
    }
    if (-not $GradleBin) {
        $wrapperCache = Join-Path $env:USERPROFILE ".gradle\wrapper\dists\gradle-$gradleVersion-bin"
        $GradleBin = Get-ChildItem -Path "$wrapperCache\*\gradle-$gradleVersion\bin\gradle.bat" -File -ErrorAction SilentlyContinue |
            Select-Object -First 1 -ExpandProperty FullName
    }
    if (-not $GradleBin) {
        New-Item -ItemType Directory -Force -Path $toolsDir | Out-Null
        $archiveName = "gradle-$gradleVersion-bin.zip"
        $archive = Join-Path $toolsDir $archiveName
        $expectedHash = '20f1b1176237254a6fc204d8434196fa11a4cfb387567519c61556e8710aed78'
        if (-not (Test-Path -LiteralPath $archive) -or (Get-FileHash -LiteralPath $archive).Hash -ne $expectedHash) {
            & curl.exe --fail --location --retry 2 --output $archive "https://downloads.gradle.org/distributions/$archiveName"
            if ($LASTEXITCODE -ne 0 -or (Get-FileHash -LiteralPath $archive).Hash -ne $expectedHash) {
                throw 'Gradle download failed SHA-256 verification.'
            }
        }
        Expand-Archive -LiteralPath $archive -DestinationPath $toolsDir -Force
        $GradleBin = $localGradle
    }
    $GradleBin = (Resolve-Path -LiteralPath $GradleBin).ProviderPath
    $env:GRADLE_USER_HOME = Join-Path $toolsDir 'gradle-home'
    $gradleCache = Join-Path $env:USERPROFILE '.gradle\caches'
    if (-not $env:GRADLE_RO_DEP_CACHE -and (Test-Path -LiteralPath (Join-Path $gradleCache 'modules-2'))) {
        $env:GRADLE_RO_DEP_CACHE = $gradleCache
    }

    & $cargo test --locked --workspace
    if ($LASTEXITCODE -ne 0) { throw "Rust tests failed ($LASTEXITCODE)." }
    & $GradleBin --no-daemon --console=plain :desktopApp:desktopTest :desktopApp:createDistributable :desktopApp:packageMsi
    if ($LASTEXITCODE -ne 0) { throw "Desktop tests or MSI packaging failed ($LASTEXITCODE)." }
    Get-Item -LiteralPath (Join-Path $projectRoot 'desktopApp\build\compose\binaries\main\msi\X-Dota SPE-1.0.0.msi')
} finally {
    Pop-Location
    foreach ($name in $savedEnvironment.Keys) {
        [Environment]::SetEnvironmentVariable($name, $savedEnvironment[$name], 'Process')
    }
}
