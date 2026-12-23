param(
    [Parameter(Mandatory)][string]$EvidencePath
)

$ErrorActionPreference = 'Stop'
$directory = [IO.Directory]::CreateTempSubdirectory('syncwave-rtc-turn-certificate-').FullName
$output = [IO.Path]::GetFullPath($EvidencePath)
New-Item -ItemType Directory -Path $output -Force | Out-Null
$log = Join-Path $output 'certificate.log'
$rootKey = Join-Path $directory 'root-key.pem'
$root = Join-Path $directory 'root.pem'
$rootDer = Join-Path $directory 'root.cer'
$leaf = Join-Path $directory 'turn.pem'
$leafKey = Join-Path $directory 'turn-key.pem'
$csr = Join-Path $directory 'turn.csr'
$extensions = Join-Path $directory 'turn.ext'
$hostname = 'turn.syncwave.test'
$tag = [Guid]::NewGuid().ToString('N').Substring(0, 10)
function Invoke-OpenSSL([string[]]$arguments) {
    & openssl.exe @arguments *>> $log
    if ($LASTEXITCODE -ne 0) {
        Get-Content -LiteralPath $log -Tail 18
        throw "OpenSSL exited with $LASTEXITCODE"
    }
}

try {
    Invoke-OpenSSL @('req','-new','-x509','-newkey','rsa:2048','-nodes','-days','1','-sha256',
        '-subj',"/CN=Syncwave RTC fixture $tag",
        '-addext','basicConstraints=critical,CA:TRUE,pathlen:0',
        '-addext','keyUsage=critical,keyCertSign,cRLSign','-keyout',$rootKey,'-out',$root)
    Invoke-OpenSSL @('x509','-in',$root,'-outform','DER','-out',$rootDer)
    Invoke-OpenSSL @('req','-new','-newkey','rsa:2048','-nodes','-sha256',
        '-subj',"/CN=$hostname",'-keyout',$leafKey,'-out',$csr)
    @('basicConstraints=critical,CA:FALSE',
        'keyUsage=critical,digitalSignature,keyEncipherment',
        'extendedKeyUsage=serverAuth',
        "subjectAltName=DNS:$hostname") | Set-Content -LiteralPath $extensions -Encoding ascii
    Invoke-OpenSSL @('x509','-req','-in',$csr,'-CA',$root,'-CAkey',$rootKey,'-CAcreateserial',
        '-extfile',$extensions,'-days','1','-sha256','-out',$leaf)
    Invoke-OpenSSL @('verify','-CAfile',$root,'-purpose','sslserver','-verify_hostname',$hostname,$leaf)
    $parsed = [Security.Cryptography.X509Certificates.X509Certificate2]::new($rootDer)
    @("directory=$directory", "hostname=$hostname", "root_thumbprint=$($parsed.Thumbprint)",
        "root_sha256=$((Get-FileHash -LiteralPath $rootDer).Hash)", "expires_utc=$($parsed.NotAfter.ToUniversalTime().ToString('o'))") |
        Set-Content -LiteralPath (Join-Path $output 'certificate.txt')
    $directory
} finally {
    foreach ($temporary in $rootKey,$csr,$extensions,(Join-Path $directory 'root.srl')) {
        if (Test-Path -LiteralPath $temporary) { Remove-Item -LiteralPath $temporary }
    }
}
