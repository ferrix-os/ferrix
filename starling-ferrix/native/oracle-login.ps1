$ErrorActionPreference='Stop'
$root=Join-Path $HOME '.ssh/ferrix-starling-oci-v1'
$opts=@('-N','-o','ExitOnForwardFailure=yes','-o','BatchMode=yes','-o','IdentitiesOnly=yes','-o','StrictHostKeyChecking=yes','-o',"UserKnownHostsFile=$HOME/.ssh/ferrix-oci-known-hosts",'-i',"$HOME/.ssh/ferrix-oci",'-L','127.0.0.1:45738:127.0.0.1:64738','opc@92.6.24.78')
$tunnel=Start-Process -FilePath ssh.exe -WindowStyle Hidden -ArgumentList $opts -PassThru
try {
    for ($i=0;$i -lt 50;$i++) {
        if ($tunnel.HasExited) {throw 'SSH forwarding failed'}
        if ([Net.NetworkInformation.IPGlobalProperties]::GetIPGlobalProperties().GetActiveTcpListeners().Port -contains 45738) {break}
        Start-Sleep -Milliseconds 200
    }
    $secure=Get-Content -LiteralPath "$root/SuperUser.dpapi"|ConvertTo-SecureString
    ([Net.NetworkCredential]::new('',$secure)).Password | python -I -u "$PSScriptRoot/oracle-login.py" "$root/public.pem" 45738
    if($LASTEXITCODE -ne 0){throw 'Private client check failed'}
} finally {
    if($secure){$secure.Dispose()}
    if(!$tunnel.HasExited){$tunnel.Kill();$tunnel.WaitForExit()}
}
