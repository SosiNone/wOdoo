param(
    [ValidateSet('Build', 'Flash', 'ProtocolCheck', 'Smoke')]
    [string]$Action = 'Build',
    [string]$Port = $env:WODOO_DISPLAY_PORT
)
$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot
$buildDir = Join-Path $repoRoot 'target/odoo-display'
New-Item -ItemType Directory -Force -Path $buildDir | Out-Null

if ($Action -in 'Flash', 'Smoke' -and !$Port) {
    throw 'Specify PORT=COMx. Disconnect the board in wOdoo or wterm and close Serial Monitor first.'
}

if ($Action -eq 'ProtocolCheck') {
    $testSource = Join-Path $repoRoot 'firmware/tests/protocol_test.cpp'
    $testExe = Join-Path $buildDir 'protocol-test.exe'
    if (Get-Command 'g++' -ErrorAction SilentlyContinue) {
        & g++ -std=c++17 -Wall -Wextra -Werror $testSource -o $testExe
    } elseif (Get-Command 'cl' -ErrorAction SilentlyContinue) {
        & cl /nologo /EHsc /std:c++17 /W4 /WX $testSource "/Fe:$testExe" "/Fo:$buildDir/protocol-test.obj"
    } elseif ($IsWindows) {
        $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
        if (!(Test-Path -LiteralPath $vswhere)) { throw 'Install the Visual Studio C++ build tools, or put g++ on PATH.' }
        $vsRoot = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
        if (!$vsRoot) { throw 'Visual Studio C++ build tools not found.' }
        $devCmd = Join-Path $vsRoot 'Common7/Tools/VsDevCmd.bat'
        # All paths here are local build paths; no user input is interpolated into cmd.
        $startInfo = [System.Diagnostics.ProcessStartInfo]::new($env:ComSpec)
        $startInfo.UseShellExecute = $false
        $startInfo.Arguments = '/d /s /c ""{0}" -no_logo -arch=x64 -host_arch=x64 && cl /nologo /EHsc /std:c++17 /W4 /WX "{1}" /Fe:"{2}" /Fo:"{3}/protocol-test.obj""' -f $devCmd, $testSource, $testExe, $buildDir
        $compileProcess = [System.Diagnostics.Process]::Start($startInfo)
        $compileProcess.WaitForExit()
        if ($compileProcess.ExitCode -ne 0) { throw 'Firmware parser compilation failed.' }
    } else { throw 'Put g++ on PATH to run the firmware parser check.' }
    if ($LASTEXITCODE -ne 0) { throw 'Firmware parser compilation failed.' }
    & $testExe
    if ($LASTEXITCODE -ne 0) { throw 'Firmware parser check failed.' }
    Write-Host 'Firmware parser, button, and cat animation checks passed.'
    exit 0
}

if ($Action -eq 'Smoke') {
    $serial = [System.IO.Ports.SerialPort]::new($Port, 115200)
    $serial.DtrEnable = $true
    $serial.RtsEnable = $false
    $serial.WriteTimeout = 1000
    $session = '0123456789abcdef'
    $prefix = "WTERM_ODOO`t3`t$session`t"
    try {
        $serial.Open()
        Write-Host 'Tap the button while a cat shows: it should react to its pose.'
        foreach ($sample in @(
            @('Typing cat / green LED / light off', "live`tok`tin`t0`t0`tready`t0`tactive"),
            @('Thinking cat while checked in and idle / green LED', "live`tok`tin`t0`t0`tready`t0`tidle"),
            @('Typing cat while checked out and active / amber LED / light on', "live`tok`tout`t255`t1`tready`t0`tactive"),
            @('Mock checked out / light on', "mock`tok`tout`t255`t1`tready`t0`tactive"),
            @('Thinking cat / mock checked out and idle / light off', "mock`tok`tout`t255`t0`tready`t0`tidle"),
            @('Check in? / Tap to confirm / bar drains, then the cat', "mock`tok`tout`t255`t0`task-in`t1`tactive"),
            @('Check out? / Tap to confirm / bar drains, then the cat', "mock`tok`tin`t255`t0`task-out`t2`tactive"),
            @('PC locked / solid teal LED / button and light off', "mock`tok`tin`t255`t0`tlocked`t0`tidle"),
            @('GPS consent / Open attendance app', "live`tok`tout`t255`t0`tgps`t0`tactive"),
            @('Typing cat / light off', "live`tok`tin`t540`t0`tready`t0`tactive"),
            @('Frozen cat / ? at upper right / light off', "live`tstale`tin`t384`t0`tidle`t0`tactive"),
            @('Typing cat without Odoo / breathing teal LED', "live`tunavailable`t-`t-`t0`tidle`t0`tactive"),
            @('NO DATA / no cat / breathing teal LED', "live`tunavailable`t-`t-`t0`tidle`t0`t-")
        )) {
            Write-Host "Display should show: $($sample[0])"
            for ($sampleSecond = 0; $sampleSecond -lt 6; $sampleSecond++) {
                $serial.Write("`n$prefix$($sample[1])`n")
                Start-Sleep -Seconds 1
            }
        }
        Write-Host 'Malformed frames should leave NO DATA unchanged.'
        $serial.Write(('x' * 200) + "`nWTERM_ODOO`t3`tlive`tok`tin`t384`n")
        Start-Sleep -Seconds 3
        $serial.Write("`n${prefix}live`tok`tout`t384`t1`tready`t0`tactive`n")
        Write-Host 'Light on and typing cat, then OFFLINE with the sleeping cat, light off and breathing red LED after 15 seconds.'
        Start-Sleep -Seconds 17
        Write-Host 'A fresh reading should recover to the typing cat immediately.'
        $serial.Write("`n${prefix}live`tok`tin`t384`t0`tready`t0`tactive`n")
        Start-Sleep -Seconds 6
        # The board answers every frame with its firmware version; show it once.
        $received = @($serial.ReadExisting() -split "`r?`n" | Where-Object { $_ })
        $firmware = $received | Where-Object { $_ -like "WTERM_FW`t*" } | Select-Object -Last 1
        if ($firmware) { Write-Host "Board firmware: version $(($firmware -split "`t")[-1])" }
        else { Write-Host 'The board did not report its firmware version: flash the current sketch.' }
        $replies = $received | Where-Object { $_ -notlike "WTERM_FW`t*" }
        if ($replies) { Write-Host "Board replies:`n$($replies -join "`n")" }
        Write-Host 'Samples complete. Reconnect the display in wOdoo or wterm to resume updates. OFFLINE returns after 15 seconds without a host.'
    } finally { $serial.Dispose() }
    exit 0
}

$cli = (Get-Command 'arduino-cli' -ErrorAction SilentlyContinue).Source
if (!$cli -and $IsWindows) {
    $cli = Join-Path $env:LOCALAPPDATA 'Programs/Arduino IDE/resources/app/lib/backend/resources/arduino-cli.exe'
}
if (!$cli -or !(Test-Path -LiteralPath $cli)) { throw 'Install Arduino CLI or Arduino IDE, or put arduino-cli on PATH.' }
$compileArgs = @('compile', '--fqbn', 'esp32:esp32:XIAO_ESP32C6:CDCOnBoot=cdc', '--build-path', $buildDir)
$compileArgs += Join-Path $repoRoot 'firmware/odoo_display'
if ($Action -eq 'Flash') { $compileArgs += @('--upload', '--port', $Port) }
& $cli @compileArgs
if ($LASTEXITCODE -ne 0) { throw "Firmware $Action failed. See docs/odoo-display.md for dependencies and USB setup." }
