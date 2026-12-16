# Generate a new verifier on the operator's Windows machine. Never print
# the password or send it to the build host. The exported database is
# only for a new empty volume. Keep the DPAPI file on this machine.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Destination)
$ErrorActionPreference = 'Stop'
if (-not $IsWindows) {throw 'Windows user DPAPI is required'}
if (Test-Path -LiteralPath $Destination) {throw 'Use a new private directory'}
$directory = New-Item -ItemType Directory -Path $Destination
$acl = Get-Acl -LiteralPath $directory.FullName
$acl.SetAccessRuleProtection($true, $false)
$sid = [System.Security.Principal.WindowsIdentity]::GetCurrent().User
$rule = [System.Security.AccessControl.FileSystemAccessRule]::new(
    $sid, 'FullControl', 'ContainerInherit, ObjectInherit', 'None', 'Allow')
$acl.SetAccessRule($rule)
Set-Acl -LiteralPath $directory.FullName -AclObject $acl
$actual = Get-Acl -LiteralPath $directory.FullName
$rules = $actual.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier])
if (-not $actual.AreAccessRulesProtected -or $rules.Count -ne 1 -or $rules[0].IdentityReference -ne $sid -or
    $rules[0].AccessControlType -ne 'Allow') {
    throw 'Unable to enforce operator-only access. No credential generated.'
}
$credential = Join-Path $directory.FullName 'SuperUser.dpapi'
$database = Join-Path $directory.FullName 'userdata.db'
$random = [byte[]]::new(24)
try {
    [Security.Cryptography.RandomNumberGenerator]::Fill($random)
    $text = [Convert]::ToHexString($random).ToLowerInvariant()
    $secure = ConvertTo-SecureString -String $text -AsPlainText -Force
    ConvertFrom-SecureString -SecureString $secure | Set-Content -LiteralPath $credential -Encoding ascii
    $readback = Get-Content -LiteralPath $credential | ConvertTo-SecureString
    if (([Net.NetworkCredential]::new('', $readback)).Password -cne $text) {throw 'DPAPI verification failed'}
    $text | python -I (Join-Path $PSScriptRoot 'fresh-seed.py') $database
    if ($LASTEXITCODE -ne 0) {throw 'Failed to initialize the database'}
    Get-FileHash -LiteralPath $database -Algorithm SHA256
} finally {
    [Array]::Clear($random,0,$random.Length)
    if ($secure) {$secure.Dispose()}
    if ($readback) {$readback.Dispose()}
    Remove-Variable text -ErrorAction SilentlyContinue
}
