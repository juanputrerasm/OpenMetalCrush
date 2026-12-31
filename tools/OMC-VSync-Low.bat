@echo off
setlocal EnableExtensions DisableDelayedExpansion
if /i not "%~x1"==".exe" (
 echo Drag your OpenMetalCrush EXE onto this BAT file.
 pause
 exit /b 1
)
set "OMC_TEST_EXE=%~f1"
set "OMC_TEST_FILE=%~f0"
powershell.exe -NoLogo -NoProfile -Command "$s=[IO.File]::ReadAllText($env:OMC_TEST_FILE); & ([scriptblock]::Create($s.Substring($s.LastIndexOf('#BEGIN-OMC-PS'))))"
set "rc=%errorlevel%"
pause
exit /b %rc%
#BEGIN-OMC-PS
$ErrorActionPreference = 'Stop'
$exe = $env:OMC_TEST_EXE
if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw 'Game executable missing.' }
$work = [IO.Path]::GetDirectoryName($exe)
Set-Location -LiteralPath $work
$track = (Read-Host 'Track ID [CRAZY98]').Trim()
if (!$track) { $track = 'CRAZY98' }
if ($track -notmatch '^[a-zA-Z0-9_]+$') { throw 'Invalid track ID.' }
$hz = (Read-Host 'Monitor refresh in Hz [120]').Trim()
if (!$hz) { $hz = '120' }
if ($hz -notmatch '^[0-9]{1,4}$' -or [int]$hz -lt 1) { throw 'Enter whole Hz.' }
$hz = [int]$hz
$root = Join-Path $env:TEMP ('OMC-VSync-Low-' + [guid]::NewGuid().ToString('N'))
$reports = Join-Path $root 'Reports'
[void][IO.Directory]::CreateDirectory($reports)
$summary = Join-Path $reports 'Summary.txt'
function Record-Line([string]$line) {
    Write-Host $line
    Add-Content -LiteralPath $summary -Encoding UTF8 -Value $line
}
function Settings-Hash {
    if ([IO.File]::Exists($original)) { return (Get-FileHash -LiteralPath $original -Algorithm SHA256).Hash }
    return 'absent'
}
$source = Join-Path $env:APPDATA 'OpenMetalCrush'
if ($env:OMC_CONFIG_DIR) {
    $source = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($env:OMC_CONFIG_DIR)
}
$original = Join-Path $source 'settings.json'
$before = Settings-Hash
$profileData = @{ graphics='off'; aa='off'; renderScale=0.5; drawCells=32; cloudQuality=0; dustAmount=0 }
if ($before -ne 'absent') {
    $saved = [IO.File]::ReadAllText($original) | ConvertFrom-Json
    foreach ($key in 'version','omcMounts') {
        if ($null -ne $saved.$key) { $profileData[$key] = $saved.$key }
    }
}
foreach ($key in 'rtShadows','rtGi','rtReflections','rtAmbientOcclusion','rtLampShadows','rtVegetationShadows','ambientOcclusion','screenSpaceReflections','taau','realisticSky','realisticWater','waterReflections','truckReflections','pbrMaterials','pbrAutoMaps','enhancedWater','rainPuddles','mirrorOn','chaseMirror','backdrops','dustEffects','evoGrass','evoForest','evoLife','terrainDetail','sunFlare','reflections','volumetricWeather','lensEffects') {
    $profileData[$key] = $false
}
$utf8 = New-Object System.Text.UTF8Encoding($false)
Record-Line ("{0} | {1} | target {2} Hz | visible fullscreen, classic, 50% per axis, AA off, 32 cells" -f [IO.Path]::GetFileName($exe),$track,$hz)
Record-Line 'Stay in the game. Each pass has 5 s warmup and 15 s measurement. Results are rendered FPS.'
Record-Line "Results folder $root"
$failures = 0
try {
    foreach ($api in 'vulkan','dx12') {
        $rates = @{}
        foreach ($sync in 'off','on') {
            $tag = "$api-$sync"
            Record-Line "Running $tag"
            try {
                $base = Join-Path $reports $tag
                $cfg = Join-Path $root "profile-$tag"
                [void][IO.Directory]::CreateDirectory($cfg)
                $profileData['vsync'] = ($sync -eq 'on')
                [IO.File]::WriteAllText((Join-Path $cfg 'settings.json'),($profileData | ConvertTo-Json -Depth 50 -Compress),$utf8)
                $env:OMC_CONFIG_DIR = $cfg
                $env:OMC_BENCH_FPS = $null
                $env:OMC_BENCH_FRAMES = "$base.csv"
                $arguments = "--graphics-api $api --vsync $sync --track $track --fullscreen --show --autopilot --bench 15 --settle 5 --graphics off --aa off --scale 0.5 --look classic --dust 0 --weather 0 --out `"$base.json`""
                $proc = Start-Process -FilePath $exe -WorkingDirectory $work -ArgumentList $arguments -RedirectStandardOutput "$base.log" -RedirectStandardError "$base.err" -Wait -PassThru
                if ($proc.ExitCode -ne 0 -or ![IO.File]::Exists("$base.json")) { throw "Exit $($proc.ExitCode). Check $tag.err and track ID." }
                $r = [IO.File]::ReadAllText("$base.json") | ConvertFrom-Json
                $m = $r.meta
                Record-Line ("  {0} {1} | {2} {3} | {4} | {5}x{6} | graphics {7}, AA {8}, scale {9}" -f $m.product,$m.adapter,$m.backend,$m.presentMode,$tag,$m.size[0],$m.size[1],$m.graphics,$m.aa,$m.renderScale)
                Record-Line ("  FPS {0} | 1% low {1} | median {2} ms | p99 {3} ms | not presented {4}" -f $r.fps,$r.onePercentLowFps,$r.frameMs.p50,$r.frameMs.p99,$m.framesNotPresented)
                if ($m.backend -ne $api -or $m.graphics -ne 'off' -or $m.aa -ne 'off' -or $m.renderScale -ne 0.5 -or $m.framesNotPresented -ne 0 -or $r.fps -le 0) { throw 'Unexpected backend, settings or missing frames. Excluded from comparison.' }
                if (($sync -eq 'on' -and $m.presentMode -ne 'Fifo') -or ($sync -eq 'off' -and $m.presentMode -notin 'Immediate','Mailbox','AutoNoVsync')) { throw 'Unexpected presentation mode. Excluded from comparison.' }
                $rates[$sync] = [double]$r.fps
            } catch {
                $failures++
                Record-Line "  WARNING $($_.Exception.Message)"
            }
        }
        if ($rates.Count -eq 2) {
            if ($rates.off -lt (1.10*$hz)) { Record-Line "$api - inconclusive. OFF has less than 10% headroom. Check driver caps or try TPARK." }
            elseif ($rates.on -gt (1.03*$hz)) { Record-Line "$api - ON exceeds target by over 3%. Check monitor Hz and pacing." }
            elseif ($rates.on -lt (0.97*$hz)) { Record-Line "$api - ON below target by over 3%. Inspect frame times." }
            else { Record-Line "$api - ON near target with clear OFF headroom." }
        }
    }
} finally {
    if ((Settings-Hash) -eq $before) { Record-Line 'Original settings.json unchanged (SHA-256 or absent before and after).' }
    else { Record-Line 'WARNING original settings changed during test. Check for another running instance. No overwrite attempted.'; $failures++ }
    foreach ($tag in 'vulkan-off','vulkan-on','dx12-off','dx12-on') {
        $dir = Join-Path $root "profile-$tag"
        if (Test-Path -LiteralPath $dir) { Remove-Item -LiteralPath $dir -Recurse -Force -ErrorAction Continue }
    }
    Compress-Archive -LiteralPath $reports -DestinationPath "$root\VSync-Results.zip"
    Start-Process notepad.exe -ArgumentList ('"' + $summary + '"')
    Start-Process explorer.exe -ArgumentList ('"' + $root + '"')
}
if ($failures) { exit 1 }
