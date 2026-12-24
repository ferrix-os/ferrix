$ErrorActionPreference = 'Stop'
$Host.UI.RawUI.WindowTitle = 'Ferrix RV64 | Tang Nano 20K | COM7 115200'
$log = Join-Path $PSScriptRoot 'build/serial.log'
[IO.Directory]::CreateDirectory((Split-Path $log)) | Out-Null
Write-Host 'Ferrix RV64   /   Tang Nano 20K   /   115200 8N1' -ForegroundColor Cyan
Write-Host 'Stage 8 sends the local kernel and matching initramfs on request. Ctrl+C disconnects.'
Write-Host "Log  $log" -ForegroundColor DarkGray
while ($true) {
    $serial = $null
    try {
        $device = Get-PnpDevice -Class Ports -PresentOnly | Where-Object { $_.InstanceId -like '*2023030621B*' }
        if (!$device -or $device.FriendlyName -notmatch '\((COM\d+)\)') {throw 'Waiting for Nano 20K'}
        $name = $Matches[1]
        $serial = [System.IO.Ports.SerialPort]::new($name,115200)
        $serial.ReadTimeout = 1000
        $serial.WriteTimeout=75000
        $serial.Open()
        $line=''
        $Host.UI.RawUI.WindowTitle = "Ferrix RV64 | Tang Nano 20K | $name 115200"
        Write-Host "Connected to $name" -ForegroundColor Green
        $nextCheck = [DateTime]::UtcNow.AddSeconds(3)
        while ($serial.IsOpen) {
            if ([DateTime]::UtcNow -gt $nextCheck) {
                if ($name -notin [System.IO.Ports.SerialPort]::GetPortNames()) {break}
                $nextCheck = [DateTime]::UtcNow.AddSeconds(3)
            }
            $chunk = $serial.ReadExisting()
            if (!$chunk) { Start-Sleep -Milliseconds 40; continue }
            $chunk = $chunk -replace '[^\x20-\x7e\r\n\t]', '?'
            [Console]::Write($chunk)
            if ((Test-Path -LiteralPath $log) -and (Get-Item -LiteralPath $log).Length -gt 4194304) {
                [IO.File]::Copy($log,"$log.previous",$true)
                [IO.File]::WriteAllText($log,'')
            }
            [IO.File]::AppendAllText($log,$chunk)
            foreach ($c in $chunk.ToCharArray()) {
                if ($c -eq "`n") {
                    if ($line.TrimEnd() -ceq 'K8!') {
                        $boot=Join-Path $PSScriptRoot 'build/boot.packet'
                        $data=[IO.File]::ReadAllBytes($boot)
                        $sha=[Security.Cryptography.SHA256]::Create()
                        $sum=[BitConverter]::ToString($sha.ComputeHash($data)).Replace('-','')
                        $sha.Dispose()
                        if ($data.Length -ne 393224 -or $sum -ne (Get-Content "$boot.sha256")) {throw 'Kernel mismatch'}
                        $serial.Write($data,0,$data.Length)
                    
                    }
                    $line=''
                } elseif ($line.Length -lt 100) {$line+=$c}
            }
        }
    } catch {
        Write-Host $_.Exception.Message -ForegroundColor Yellow
    } finally {
        if ($serial) {$serial.Dispose()}
    }
    Start-Sleep -Seconds 2
}
