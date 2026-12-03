# Builds for Windows 7. Default: 32-bit, which runs on Windows 7 x86 and x64.
param(
    [ValidateSet('x86', 'x64')] [string]$Arch = 'x86',
    [string]$VsPath = ''
)
$ErrorActionPreference = 'Stop'

if (-not $VsPath) {
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    # VS 2022 (toolset v143) still produces binaries that run on Windows 7.
    $VsPath = & $vswhere -products '*' -version '[17.0,18.0)' -latest -property installationPath
}
if (-not $VsPath) { throw 'Visual Studio 2022 with C++ not found.' }

$vcArch = if ($Arch -eq 'x86') { 'amd64_x86' } else { 'amd64' }
$target = if ($Arch -eq 'x86') { 'i686-win7-windows-msvc' } else { 'x86_64-win7-windows-msvc' }

cmd /c "`"$VsPath\VC\Auxiliary\Build\vcvarsall.bat`" $vcArch >nul && set" | ForEach-Object {
    if ($_ -match '^([^=]+)=(.*)$') { Set-Item -Path "env:$($Matches[1])" -Value $Matches[2] }
}
$env:CMAKE_GENERATOR = 'Visual Studio 17 2022'

cargo build --release --target $target
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item "target\$target\release\fluxer-lite.exe" "dist\fluxer-lite-$Arch.exe" -Force
Get-Item "dist\fluxer-lite-$Arch.exe" | Select-Object Name, Length
