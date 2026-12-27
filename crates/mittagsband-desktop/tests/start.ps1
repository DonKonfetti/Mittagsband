# Prüft unter Windows, dass das Programm sein Fenster öffnet, sich schließen lässt und ohne
# Zustimmung nichts anlegt: ./tests/start.ps1 <programm>
param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference = 'Stop'

# Ohne --data-dir, damit der übliche Ordner im Benutzerverzeichnis geprüft wird.
$folder = New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) "mittagsband-fenstertest-$PID")
$data = Join-Path $folder '.mittagsband'
$own = $env:USERPROFILE
$env:USERPROFILE = $folder.FullName
try {
  # The first start is slow and may close while the window is still being built, the last one
  # closes a loaded page. In between, the series aims at the few milliseconds after the window
  # is built and before the page has loaded (issue 22). It does not hit them every time;
  # the unit tests cover that state reliably.
  $waits = @(5000) + (300..440 | Where-Object { $_ % 10 -eq 0 }) + @(5000)
  foreach ($wait in $waits) {
    $process = Start-Process -FilePath $Executable -PassThru
    $null = $process.Handle # Without the handle, ExitCode stays empty.
    try {
      # The title tells the window apart from the error dialog of a failed start.
      $shown = $false
      for ($i = 0; $i -lt 1500 -and -not $shown -and -not $process.HasExited; $i++) {
        Start-Sleep -Milliseconds 20
        $process.Refresh()
        $shown = -not $process.HasExited -and $process.MainWindowTitle -eq 'Mittagsband'
      }
      if (-not $shown) { throw 'No application window found' }
      Start-Sleep -Milliseconds $wait
      $process.Refresh()
      if ($process.HasExited) { throw 'Application exited after opening its window' }
      if (-not $process.CloseMainWindow()) { throw 'Window does not accept closing' }
      if (-not $process.WaitForExit(20000)) { throw "Application did not exit after closing its window, $wait ms after it opened" }
      if ($process.ExitCode -ne 0) { throw "Exit code $($process.ExitCode)" }
      if (Test-Path $data) { throw 'Data created without consent' }
    } finally {
      if (-not $process.HasExited) { $process.Kill() }
    }
  }
} finally {
  $env:USERPROFILE = $own
  Remove-Item -Recurse -Force $folder -ErrorAction SilentlyContinue
}
