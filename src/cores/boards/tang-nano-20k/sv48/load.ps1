param([Parameter(Mandatory)][ValidatePattern('^[0-9A-Za-z]+B$')][string]$Serial)
$ErrorActionPreference='Stop'
$which='nano'
$packet=Join-Path $PSScriptRoot "$which.packet"
$fs=Join-Path $PSScriptRoot 'project.fs'
$report=Get-Content (Join-Path $PSScriptRoot 'project_tr_content.html') -Raw
foreach($test in 'Setup','Hold'){
 if($report -notmatch "Numbers of $test Violated Endpoints</td>\s*<td>0</td>"){throw "Timing failed: $test"}
}
foreach($file in $fs,$packet){
 if((Get-FileHash $file).Hash -ne (Get-Content "$file.sha256")){throw "Changed file: $file"}
}
$bytes=[IO.File]::ReadAllBytes($packet)
$port=@(Get-PnpDevice -Class Ports -PresentOnly | Where-Object { $_.InstanceId -eq "FTDIBUS\VID_0403+PID_6010+$Serial\0000" -and $_.FriendlyName -like '*(COM7)' })
if($port.Count -ne 1){throw 'Expected Nano 20K on COM7'}
$cli=Get-Item C:/Gowin/*/Programmer/bin/programmer_cli.exe
$serial=[IO.Ports.SerialPort]::new('COM7',921600)
$serial.WriteTimeout=90000
Push-Location $cli.DirectoryName
try {

 & "$PSScriptRoot/verify-bridge.ps1"
 '' | & $cli.FullName --device GW2AR-18C --location 385 --operation_index 2 --fsFile $fs
 if($LASTEXITCODE){throw 'SRAM load failed'}
 $serial.Open()
 Start-Sleep -Milliseconds 300
 $serial.DiscardInBuffer()
 for($i=0;$i -lt $bytes.Length;$i+=32768){
  $serial.Write($bytes,$i,[Math]::Min(32768,$bytes.Length-$i))
 }
 Write-Host "Sent $($bytes.Length) bytes"
 $log=Join-Path $PSScriptRoot ("$which-board-"+(Get-Date -Format yyyyMMdd-HHmmss)+'.log')
 $limit=[DateTime]::UtcNow.AddSeconds(3600)
 $output=''
 while([DateTime]::UtcNow -lt $limit){
  $chunk=$serial.ReadExisting()
  if(!$output -and [DateTime]::UtcNow -gt $limit.AddSeconds(-3585)){throw "No UART response after transfer"}
  if($chunk){
   [IO.File]::AppendAllText($log,$chunk)
   [Console]::Write($chunk)
   $output+=$chunk
   if($output -match '(?m)^FERRIX-BOOT-OK stages 1-12[\r\n]'){return}
   if($output -match '(?m)^FERRIX-(PANIC|BOOT-UNCHECKED)[^\r\n]*[\r\n]'){throw "Checked boot failed, see $log"}
   if($output -match 'FX-[0-9]{4}  [^\r\n]+[\r\n]|! [0-9A-F]{16} '){throw "Boot stopped, see $log"}
  }
  Start-Sleep -Milliseconds 25
 }
 throw "No terminal marker, inspect $log"
} finally {
 $serial.Dispose()
 Pop-Location
}
