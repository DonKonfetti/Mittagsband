# Prüft unter Windows, dass das Programm sein Fenster öffnet, sich schließen lässt und ohne
# Zustimmung nichts anlegt: ./tests/start.ps1 <programm>
param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference = 'Stop'

$data = Join-Path ([IO.Path]::GetTempPath()) "mittagsband-fenstertest-$PID"
# The first start is slow and may close while the window is still being built, the last one
# closes a loaded page. In between, the series aims at the few milliseconds after the window
# is built and before the page has loaded (issue 22). It does not hit them every time;
# the unit tests cover that state reliably.
$waits = @(5000) + (300..440 | Where-Object { $_ % 10 -eq 0 }) + @(5000)
foreach ($wait in $waits) {
  $process = Start-Process -FilePath $Executable -ArgumentList '--data-dir', "`"$data`"" -PassThru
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
