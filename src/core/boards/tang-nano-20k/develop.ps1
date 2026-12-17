# Rebuild the JTAG-only variant. -Load replaces volatile SRAM on the named board.
param([switch]$Load,[switch]$Replay)
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    if ($Replay) {
        $Load=$true
        foreach ($artifact in 'dev.fs','boot.packet','expected.txt','tmp-expected.txt','maps') {
            $hash=(Get-FileHash "build/$artifact").Hash
            if ($hash -ne (Get-Content "build/$artifact.sha256")) {throw "Changed $artifact"}
        }
    } else {
        wsl.exe -d Ubuntu -- bash -lc 'sh tools.sh && . ./env.sh && sh user.sh && bash shell.sh > build/bb.log 2>&1'
        if ($LASTEXITCODE) {throw 'ELF build failed'}
        python kernel.py
        if ($LASTEXITCODE) {throw 'Kernel build failed'}
        $start=Get-Date
        & (Get-Item C:/Gowin/*/IDE/bin/gw_sh.exe).FullName build.tcl *> build/dev.log
        if ($LASTEXITCODE -or !(Select-String 'Bitstream generation completed' build/dev.log)) {throw 'See build/dev.log'}
        $file=Get-Item impl/pnr/project.fs
        $timing=Get-Item impl/pnr/project_tr_content.html
        if ($file.LastWriteTime -lt $start -or $timing.LastWriteTime -lt $start) {throw 'Stale output'}
        $report=Get-Content $timing.FullName -Raw
        foreach ($test in 'Setup','Hold') {
            if ($report -notmatch "Numbers of $test Violated Endpoints</td>\s*<td>0</td>") {throw "$test timing"}
        }
        Copy-Item $file.FullName build/dev.fs -Force
        Get-FileHash build/dev.fs
        foreach ($artifact in 'dev.fs','boot.packet','expected.txt','tmp-expected.txt','maps') {
            (Get-FileHash "build/$artifact").Hash | Set-Content -Encoding ascii "build/$artifact.sha256"
        }
    }
    if ($Load) {
        $p=Get-PnpDevice -Class Ports -PresentOnly | Where-Object { $_.InstanceId -like '*2023030621B*' -and $_.FriendlyName -like '*(COM7)' }
        if (!$p) {throw 'Wrong serial port'}
        $cli=(Get-Item C:/Gowin/*/Programmer/bin/programmer_cli.exe).FullName
        $cables=& $cli --scan-cables
        if (@($cables | Where-Object {$_ -match 'Cable found:.*A/0/385/'}).Count -ne 1) {throw 'Wrong JTAG location'}
        $log=(Resolve-Path build/serial.log).Path
        $before=(Get-Item $log).Length
        & $cli --device GW2AR-18C --location 385 --operation_index 2 --fsFile (Resolve-Path build/dev.fs).Path
        if ($LASTEXITCODE) {throw 'SRAM load failed'}
        $limit=[DateTime]::UtcNow.AddSeconds(95)
        do {
            Start-Sleep -Milliseconds 500
            $text=[IO.File]::ReadAllText($log)
            if ($text.Length -lt $before) {throw 'Serial log rotated'}
            $text=$text.Substring($before)
        } until ($text -match '(?s)JTAG stage 1: handoff verified.*(boot failed|FERRIX-BOOT-OK stages 1-8)' -or [DateTime]::UtcNow -gt $limit)
        $text | Set-Content -Encoding ascii build/dev-uart.log
        $text
        python verify.py build/dev-uart.log
        if ($LASTEXITCODE) {throw 'No matching stage 8 boot. Check the console.'}
    }
} finally {
    Pop-Location
}
