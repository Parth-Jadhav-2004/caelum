param([Parameter(Mandatory)][string]$Installer)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or !$env:RUNNER_TEMP) {
    throw 'Run this test on the disposable Windows CI runner.'
}

function Invoke-Installer([string]$Path, [string]$Arguments) {
    $process = Start-Process -FilePath $Path -ArgumentList $Arguments -WindowStyle Hidden -Wait -PassThru
    if ($process.ExitCode -ne 0) { throw "Installer exited with $($process.ExitCode)" }
}

$registry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
$app = Join-Path $registry 'Caelum'
$preview = Join-Path $registry 'CaelumNative'
$legacy = Join-Path $env:LOCALAPPDATA 'Caelum'
$previewFolder = Join-Path $env:LOCALAPPDATA 'Programs\Caelum Native'
$programs = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
$menu = Join-Path $programs 'Caelum.lnk'
$startup = Join-Path $programs 'Startup\Caelum.lnk'
$previewMenu = Join-Path $programs 'Caelum Native.lnk'
foreach ($path in @($app, $preview, $legacy, $previewFolder, $menu, $startup, $previewMenu)) {
    if (Test-Path -LiteralPath $path) { throw "Unexpected existing Caelum installation at $path" }
}

# Reproduce the retired preview registration without downloading a historical release.
$previewSetup = Join-Path $env:RUNNER_TEMP 'caelum-preview-fixture.exe'
$previewSource = Join-Path $env:RUNNER_TEMP 'caelum-preview-fixture.nsi'
@'
Unicode true
Name "Caelum Native"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\Caelum Native"
RequestExecutionLevel user
!define PREVIEW "Software\Microsoft\Windows\CurrentVersion\Uninstall\CaelumNative"

Section
  SetOutPath "$INSTDIR"
  FileOpen $0 "$INSTDIR\caelum.exe" w
  FileClose $0
  FileOpen $0 "$INSTDIR\caelum-native.install" w
  FileClose $0
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKCU "${PREVIEW}" "InstallLocation" "$INSTDIR"
  CreateShortCut "$SMPROGRAMS\Caelum Native.lnk" "$INSTDIR\caelum.exe"
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\caelum.exe"
  Delete "$INSTDIR\caelum-native.install"
  Delete "$SMPROGRAMS\Caelum Native.lnk"
  DeleteRegKey HKCU "${PREVIEW}"
SectionEnd
'@ | Set-Content -LiteralPath $previewSource -Encoding ascii
& makensis "/DOUTPUT=$previewSetup" $previewSource
if ($LASTEXITCODE -ne 0) { throw 'Could not build preview installer fixture' }
Invoke-Installer $previewSetup '/S'
if (!(Test-Path -LiteralPath $preview)) { throw 'Preview setup failed' }

# Reproduce the original NSIS registration with a quoted path and a synthetic profile.
New-Item -ItemType Directory -Path "$legacy\models",(Split-Path $startup) -Force | Out-Null
New-Item -Path $app | Out-Null
New-ItemProperty -Path $app -Name InstallLocation -Value ('"' + $legacy + '"') | Out-Null
New-ItemProperty -Path $app -Name MainBinaryName -Value 'caelum-desktop.exe' | Out-Null
foreach ($name in @('caelum-desktop.exe', 'uninstall.exe', 'history.sqlite3', 'models\fixture')) {
    Set-Content -LiteralPath (Join-Path $legacy $name) -Value 'synthetic fixture'
}
$shell = New-Object -ComObject WScript.Shell
$shortcut = $shell.CreateShortcut($startup)
$shortcut.TargetPath = "$previewFolder\caelum.exe"
$shortcut.Arguments = '--background'
$shortcut.Save()
$data = @("$legacy\history.sqlite3", "$legacy\models\fixture")
$hashes = (Get-FileHash -LiteralPath $data).Hash -join ','

Invoke-Installer $Installer '/S'
$notices = @{ 'LICENSE' = 'LICENSE.txt'; 'THIRD_PARTY_NOTICES.md' = 'THIRD_PARTY_NOTICES.txt' }
foreach ($name in $notices.Keys) {
    if (Test-Path -LiteralPath "$legacy\$name") { throw "Unexpected root notice $name" }
    Copy-Item -LiteralPath "$legacy\licenses\$($notices[$name])" -Destination "$legacy\$name"
}
Invoke-Installer $Installer '/S'
foreach ($name in $notices.Keys) {
    if (Test-Path -LiteralPath "$legacy\$name") { throw "Upgrade left $name in the root" }
    $installed = Get-FileHash -LiteralPath "$legacy\licenses\$($notices[$name])"
    $source = Get-FileHash -LiteralPath "$PSScriptRoot\..\$name"
    if ($installed.Hash -ne $source.Hash) { throw "Changed license content for $name" }
}
# The updater must wait for exit and refuse replacement if another session wins.
$fixture = Join-Path $env:RUNNER_TEMP 'update handoff'
$queue = New-Item -ItemType Directory -Path "$fixture\updates\pending" -Force
$queued = Join-Path $queue.FullName 'caelum-update.exe'
Copy-Item -LiteralPath $Installer -Destination $queued
$lock = [IO.File]::Open("$fixture\native.lock", 'OpenOrCreate', 'ReadWrite', 'None')
try {
    $parent = Start-Process powershell.exe -WindowStyle Hidden -PassThru -ArgumentList '-NoProfile -Command "Start-Sleep -Seconds 6"'
    $attempt = Start-Process $queued -WindowStyle Hidden -PassThru -ArgumentList "/S /UPDATEPID=$($parent.Id) /D=$legacy"
    if ($attempt.WaitForExit(1500)) { throw 'Update did not wait for the running app' }
    if (!$attempt.WaitForExit(90000) -or $attempt.ExitCode -ne 2) {
        throw 'Update did not fail closed with another session active'
    }
    if (!(Test-Path -LiteralPath $queued)) { throw 'Failed update lost the retry package' }
} finally {
    $lock.Dispose()
}
$registration = Get-ItemProperty -LiteralPath $app
if ($registration.DisplayName -ne 'Caelum' -or $registration.InstallLocation -ne $legacy) {
    throw 'Caelum did not upgrade in place'
}
foreach ($path in @($preview, $previewMenu, "$previewFolder\caelum.exe", "$legacy\caelum-desktop.exe")) {
    if (Test-Path -LiteralPath $path) { throw "An older app entry remains at $path" }
}
foreach ($path in @($menu, $startup)) {
    if (!(Test-Path -LiteralPath $path) -or $shell.CreateShortcut($path).TargetPath -ne "$legacy\caelum.exe") {
        throw "Shortcut did not migrate at $path"
    }
}
if ($shell.CreateShortcut($startup).Arguments -ne '--background') { throw 'Startup arguments were lost' }
& "$legacy\caelum.exe" --profile (Join-Path $env:RUNNER_TEMP 'caelum-upgrade-smoke') models list
if ($LASTEXITCODE) { throw 'Upgraded executable failed' }
if (((Get-FileHash -LiteralPath $data).Hash -join ',') -ne $hashes) { throw 'Upgrade modified profile data' }
Invoke-Installer "$legacy\uninstall.exe" '/S'
foreach ($path in @($app, $menu, $startup, "$legacy\caelum.exe")) {
    if (Test-Path -LiteralPath $path) { throw "Uninstall left a Caelum entry at $path" }
}
if (((Get-FileHash -LiteralPath $data).Hash -join ',') -ne $hashes) { throw 'Uninstall modified profile data' }
