#Requires -Version 7.0
$ErrorActionPreference = 'Stop'

$installer = Join-Path $PSScriptRoot '../../install.ps1'
$fixture = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
$version = 'v9.8.7'
$package = "sotto-$version-x86_64-pc-windows-msvc"
$asset = "$package.zip"
$bundle = "$asset.sigstore.json"
$releaseUrl = "https://github.com/getsotto/sotto/releases/download/$version"
$environment = @{
    SOTTO_INSTALL_DIR = (Join-Path $fixture 'install')
    SOTTO_VERSION = $version
    SOTTO_REQUIRE_SIGNATURE = '1'
    SOTTO_ARCHIVE_SHA256 = $null
}
$previousEnvironment = @{}
foreach ($name in $environment.Keys) {
    $previousEnvironment[$name] = [Environment]::GetEnvironmentVariable($name)
}

function Invoke-RestMethod {
    throw 'Unexpected release lookup in the offline test'
}

function Invoke-WebRequest {
    param([switch]$UseBasicParsing, [string]$Uri, [string]$OutFile)

    $name = $Uri.Substring($releaseUrl.Length + 1)
    if ($Uri -cne "$releaseUrl/$name" -or $name -cnotin @($asset, 'SHA256SUMS', $bundle)) {
        throw "Unexpected download URL '$Uri'"
    }
    $downloads[$name] = $OutFile
    if ($name -ceq $bundle -and $case.Name -eq 'missing') {
        throw 'Fixture bundle is unavailable'
    }
    Copy-Item -LiteralPath (Join-Path $fixture $name) -Destination $OutFile
}

try {
    foreach ($name in $environment.Keys) {
        [Environment]::SetEnvironmentVariable($name, $environment[$name])
    }

    $packageDir = Join-Path $fixture $package
    $installDir = $environment.SOTTO_INSTALL_DIR
    New-Item -ItemType Directory -Path $packageDir, $installDir -Force | Out-Null
    $fixtureBinary = Join-Path $packageDir 'sotto.exe'
    $installedBinary = Join-Path $installDir 'sotto.exe'
    [IO.File]::WriteAllBytes($fixtureBinary, [byte[]]@(1, 2, 255))
    $releaseHash = (Get-FileHash -LiteralPath $fixtureBinary).Hash
    $archive = Join-Path $fixture $asset
    Compress-Archive -LiteralPath $packageDir -DestinationPath $archive
    $archiveHash = (Get-FileHash -LiteralPath $archive).Hash
    Set-Content -LiteralPath (Join-Path $fixture 'SHA256SUMS') -Value "$archiveHash  $asset"
    $archivePin = $archiveHash.ToLowerInvariant()
    $wrongPin = '0' * 64
    if ($wrongPin -ceq $archivePin) {
        $wrongPin = '1' * 64
    }

    $cosignStub = Join-Path $fixture 'cosign.ps1'
    $cosignLog = Join-Path $fixture 'cosign-args.txt'
    Set-Content -LiteralPath $cosignStub -Value @'
Set-Content -LiteralPath (Join-Path $PSScriptRoot 'cosign-args.txt') -Value $args
if ((Get-Content -LiteralPath $args[2] -Raw).Trim() -ceq 'valid') {
    exit 0
}
exit 1
'@
    Set-Alias -Name cosign -Value $cosignStub -Scope Local

    $cases = @(
        @{ Name = 'missing'; Error = 'error: could not download the Sigstore signature bundle - refusing to install' }
        @{ Name = 'invalid'; Error = 'error: Sigstore verification FAILED - refusing to install' }
        @{ Name = 'valid'; Error = $null }
        @{ Name = 'valid'; Pin = $archivePin; Label = 'matching archive pin'; Error = $null }
        @{
            Name = 'valid'
            Pin = $wrongPin
            Label = 'mismatching archive pin'
            Error = 'error: SOTTO_ARCHIVE_SHA256 does not match the downloaded archive - refusing to install'
        }
        @{
            Name = 'valid'
            Pin = "$archivePin`n"
            Label = 'malformed archive pin'
            Error = 'error: SOTTO_ARCHIVE_SHA256 must contain exactly 64 lowercase hexadecimal characters'
        }
    )
    foreach ($case in $cases) {
        $label = if ($case.Label) { $case.Label } else { "strict $($case.Name) signature" }
        if ($case.ContainsKey('Pin')) {
            $env:SOTTO_ARCHIVE_SHA256 = $case.Pin
        } else {
            Remove-Item Env:SOTTO_ARCHIVE_SHA256 -ErrorAction SilentlyContinue
        }
        $downloads = @{}
        Remove-Item -LiteralPath $cosignLog -ErrorAction SilentlyContinue
        Set-Content -LiteralPath (Join-Path $fixture $bundle) -Value $case.Name
        [IO.File]::WriteAllBytes($installedBinary, [byte[]]@(255, 0, 3))
        $oldHash = (Get-FileHash -LiteralPath $installedBinary).Hash

        $actualError = $null
        try {
            & $installer
        } catch {
            $actualError = $_.Exception.Message
        }
        if ($actualError -cne $case.Error) {
            throw "$label expected error '$($case.Error)', got '$actualError'"
        }
        if (-not $downloads.ContainsKey($bundle)) {
            throw "$label did not request the bundle"
        }

        if ($case.Name -eq 'missing') {
            if (Test-Path -LiteralPath $cosignLog) {
                throw 'Cosign ran without a bundle'
            }
        } else {
            $expectedArguments = @(
                'verify-blob', '--bundle', $downloads[$bundle],
                '--certificate-identity', "https://github.com/getsotto/sotto/.github/workflows/release.yml@refs/tags/$version",
                '--certificate-oidc-issuer', 'https://token.actions.githubusercontent.com',
                $downloads[$asset]
            )
            $actualArguments = @(Get-Content -LiteralPath $cosignLog)
            if ($actualArguments.Count -ne $expectedArguments.Count -or
                ($actualArguments -join "`n") -cne ($expectedArguments -join "`n")) {
                throw "$label passed unexpected arguments to cosign: $actualArguments"
            }
        }

        $expectedHash = if ($null -eq $case.Error) { $releaseHash } else { $oldHash }
        if ((Get-FileHash -LiteralPath $installedBinary).Hash -cne $expectedHash) {
            throw "$label left unexpected bytes in sotto.exe"
        }
        Write-Host "PASS: $label"
    }
} finally {
    foreach ($name in $previousEnvironment.Keys) {
        if ($null -eq $previousEnvironment[$name]) {
            Remove-Item "Env:$name" -ErrorAction SilentlyContinue
        } else {
            [Environment]::SetEnvironmentVariable($name, $previousEnvironment[$name])
        }
    }
    if (Test-Path -LiteralPath $fixture) {
        Remove-Item -LiteralPath $fixture -Recurse -Force
    }
}

foreach ($name in $previousEnvironment.Keys) {
    if ([Environment]::GetEnvironmentVariable($name) -cne $previousEnvironment[$name]) {
        throw "The installer fixture did not restore $name"
    }
}
