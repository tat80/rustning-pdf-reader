$ErrorActionPreference = "Stop"

$androidDir = Join-Path $env:USERPROFILE ".android"
$keystore = Join-Path $androidDir "rustning-pdf-reader-release.keystore"
$passwordFile = Join-Path $androidDir "rustning-pdf-reader-release-password.xml"
$manifest = Join-Path $PSScriptRoot "..\android\Cargo.toml"

$sdk = if ($env:ANDROID_HOME) {
    $env:ANDROID_HOME
} elseif ($env:ANDROID_SDK_ROOT) {
    $env:ANDROID_SDK_ROOT
} else {
    Join-Path $env:LOCALAPPDATA "Android\Sdk"
}
if (-not (Test-Path $sdk)) {
    throw "Android SDK not found: $sdk"
}
$ndks = Get-ChildItem (Join-Path $sdk "ndk") -Directory -ErrorAction SilentlyContinue |
    Sort-Object Name -Descending
if (-not $ndks) {
    throw "Android NDK not found under $sdk\ndk"
}
$env:ANDROID_HOME = $sdk
$env:ANDROID_SDK_ROOT = $sdk
$env:ANDROID_NDK_HOME = $ndks[0].FullName

$jbr = "C:\Program Files\Android\Android Studio\jbr"
if ((-not $env:JAVA_HOME) -and (Test-Path $jbr)) {
    $env:JAVA_HOME = $jbr
}

if (-not (Test-Path $keystore)) {
    throw "Release keystore not found: $keystore"
}
if (-not (Test-Path $passwordFile)) {
    throw "Release keystore password not found: $passwordFile"
}

$securePassword = Import-Clixml $passwordFile
$credential = [System.Management.Automation.PSCredential]::new("release", $securePassword)
$password = $credential.GetNetworkCredential().Password
$tomlPassword = $password.Replace("\", "\\").Replace('"', '\"')
$tomlKeystore = $keystore.Replace("\", "/")

try {
    $originalCargoToml = Get-Content $manifest -Raw
    $cargoToml = $originalCargoToml
    $cargoToml += "`r`n[package.metadata.android.signing.release]`r`n"
    $cargoToml += "path = `"$tomlKeystore`"`r`n"
    $cargoToml += "keystore_password = `"$tomlPassword`"`r`n"
    [IO.File]::WriteAllText($manifest, $cargoToml, [Text.UTF8Encoding]::new($false))

    Push-Location (Split-Path $manifest)
    try {
        cargo apk2 build --release
    }
    finally {
        Pop-Location
    }
    if ($LASTEXITCODE -ne 0) {
        exit $LASTEXITCODE
    }
}
finally {
    [IO.File]::WriteAllText($manifest, $originalCargoToml, [Text.UTF8Encoding]::new($false))
}
