# Lists the DLLs an executable imports, also delayed ones, and rejects the Visual C++ runtime:
# Windows does not ship it, but build machines have it, so a mere start proves nothing.
param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference = 'Stop'

$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
$dumpbin = & $vswhere -latest -products * -find 'VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe' |
  Select-Object -Last 1
if (-not $dumpbin) { throw 'dumpbin.exe not found' }

$output = & $dumpbin /NOLOGO /DEPENDENTS (Resolve-Path $Executable).Path
if ($LASTEXITCODE -ne 0) { throw "dumpbin failed: $output" }
$libraries = $output | Where-Object { $_ -match '^\s+\S+\.dll\s*$' } | ForEach-Object { $_.Trim() }
$libraries
if ($libraries -notcontains 'KERNEL32.dll') { throw 'Import list is incomplete' }

$runtime = $libraries | Where-Object { $_ -match '^(vcruntime|msvcp|msvcr\d|concrt|vcomp|vccorlib)' }
if ($runtime) { throw "Executable depends on the Visual C++ runtime: $runtime" }
