param(
    [string]$Launcher,
    [string]$Cli,
    [ValidateRange(1, 120)]
    [int]$TimeoutSeconds = 30
)

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
if (-not $Launcher) {
    $Launcher = Join-Path $projectRoot 'desktopApp\build\compose\binaries\main\app\X-Dota SPE\X-Dota SPE.exe'
}
if (-not $Cli) {
    $Cli = Join-Path $projectRoot 'target\release\x-dota-spe.exe'
}
$Launcher = (Get-Item -LiteralPath $Launcher).FullName
$Cli = (Get-Item -LiteralPath $Cli).FullName

$fixtureBase = New-Item -ItemType Directory -Force -Path (Join-Path $projectRoot 'target\test-data')
$fixtureName = 'windows-package-' + [Guid]::NewGuid().ToString('N')
$fixture = New-Item -ItemType Directory -Path (Join-Path $fixtureBase.FullName $fixtureName)
$profile = Join-Path $fixture.FullName 'app'
$config = Join-Path $profile 'config.json'
$process = $null

try {
    $start = New-Object System.Diagnostics.ProcessStartInfo
    $start.FileName = $Launcher
    $start.WorkingDirectory = Split-Path -Parent $Launcher
    $start.UseShellExecute = $false
    $start.EnvironmentVariables['X_DOTA_SPE_PROFILE'] = $profile
    $start.EnvironmentVariables['X_DOTA_SPE_NAME'] = 'X-Dota Windows package check'
    # Include only Windows and the packaged app directory. jpackage normally
    # relaunches itself to add that directory, which changes the window's PID.
    $appBin = Join-Path $start.WorkingDirectory 'app'
    $start.EnvironmentVariables['Path'] = "$env:SystemRoot\System32;$env:SystemRoot;$appBin"
    $process = [System.Diagnostics.Process]::Start($start)
    $elapsed = [System.Diagnostics.Stopwatch]::StartNew()
    $port = $null
    while ($elapsed.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
        $process.Refresh()
        if ($process.HasExited) {
            throw "Packaged app exited with code $($process.ExitCode) before its window and service were ready."
        }
        if ($process.MainWindowTitle -eq 'X-Dota SPE' -and $process.Responding -and (Test-Path -LiteralPath $config)) {
            foreach ($line in (& "$env:SystemRoot\System32\netstat.exe" -ano -p tcp)) {
                if ($line -match '^\s*TCP\s+(?:0\.0\.0\.0|127\.0\.0\.1):(\d+)\s+0\.0\.0\.0:0\s+\S+\s+(\d+)\s*$' -and [int]$Matches[2] -eq $process.Id) {
                    $port = [int]$Matches[1]
                    break
                }
            }
            if ($port) { break }
        }
        Start-Sleep -Milliseconds 250
    }
    if (-not $port) {
        throw "Packaged app did not show its window and start its native service within $TimeoutSeconds seconds."
    }

    $expected = (Get-Content -LiteralPath $config -Raw -Encoding UTF8 | ConvertFrom-Json).identity
    $identityJson = & $Cli --profile (Join-Path $fixture.FullName 'cli') --json inspect "127.0.0.1:$port"
    if ($LASTEXITCODE -ne 0) { throw 'CLI could not inspect the packaged app service.' }
    $actual = $identityJson | ConvertFrom-Json
    if ($actual.id -ne $expected.id -or $actual.platform -ne 'windows') {
        throw 'The packaged app service reported an unexpected Windows identity.'
    }
    Write-Output "PASS: packaged app window was responsive, and the native Windows service answered on 127.0.0.1:$port."
} finally {
    if ($process) {
        if (-not $process.HasExited) {
            $process.Kill()
            $process.WaitForExit(5000) | Out-Null
        }
        $process.Dispose()
    }
    $resolvedFixture = (Resolve-Path -LiteralPath $fixture.FullName).ProviderPath
    if ($resolvedFixture -eq (Join-Path $fixtureBase.FullName $fixtureName)) {
        Remove-Item -LiteralPath $resolvedFixture -Recurse -Force
    }
}
