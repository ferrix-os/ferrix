$Host.UI.RawUI.WindowTitle = 'Ferrix | Tang Nano 20K | COM7 921600 | Live UART mirror'
Write-Host "Live UART mirror. The loader owns COM7. Ctrl+C closes only this viewer." -ForegroundColor Cyan
$name = ''
$offset = 0
while ($true) {
 $newest = Get-ChildItem -LiteralPath $PSScriptRoot -Filter 'nano-board-*.log' | Sort-Object Name | Select-Object -Last 1
 if ($newest) {
  if ($name -ne $newest.Name -or $newest.Length -lt $offset) {
   $name = $newest.Name
   $offset = 0
   Write-Host "`n--- $name ---" -ForegroundColor Cyan
  }
  if ($newest.Length -gt $offset) {
   try {
    $stream = [IO.File]::Open($newest.FullName, 'Open', 'Read', 'ReadWrite')
    try {
     $stream.Position = $offset
     $reader = [IO.StreamReader]::new($stream)
     $chunk = $reader.ReadToEnd()
     $offset = $stream.Position
     [Console]::Write($chunk)
    } finally { $stream.Dispose() }
   } catch [IO.IOException] {}
  }
 }
 Start-Sleep -Milliseconds 250
}
