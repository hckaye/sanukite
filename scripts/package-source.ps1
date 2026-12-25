#requires -Version 7.4
# Build a source snapshot without caches, local builds, account state or signing material.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Push-Location "$PSScriptRoot/.."
try {
    [IO.Directory]::CreateDirectory((Join-Path $PWD 'dist')) | Out-Null
    $inputs = @(
        '.github/workflows','.gitattributes','.gitignore','Cargo.toml','Cargo.lock','README.md','HANDOFF.md','PLAN.md',
        'LICENSE','LICENSE-APACHE','LICENSE-MOBILE','docs','crates','plugins','scripts',
        'apps/android/.gitignore','apps/android/app','apps/android/build-native.ps1','apps/android/build-native.sh',
        'apps/android/gradle','apps/android/gradlew','apps/android/gradlew.bat','apps/android/gradle.properties',
        'apps/android/settings.gradle.kts','apps/apple/.gitignore','apps/apple/iOS','apps/apple/macOS',
        'apps/apple/Shared','apps/apple/Tests','apps/apple/UITests','apps/apple/build-native.sh','apps/apple/project.yml',
        'apps/linux/src','apps/linux/Cargo.lock','apps/linux/Cargo.toml','apps/linux/sanukite.apparmor',
        'apps/linux/org.sanukite.Desktop.desktop','apps/linux/org.sanukite.Desktop.svg','apps/windows',
        'services/sync/package.json','services/sync/pnpm-lock.yaml','services/sync/pnpm-workspace.yaml','services/sync/wrangler.toml',
        'services/sync/src','services/sync/test','services/sync/tools'
    )
    $zip = 'dist/Sanukite-Source.zip'
    tar.exe -a -c -f $zip --exclude apps/windows/obj --exclude apps/windows/bin --exclude apps/android/app/build --exclude '*.keystore' --exclude '*.jks' --exclude '*.p12' --exclude '*.user' --exclude '*.pfx' --exclude '*.env' --exclude '*.local.json' @inputs
    $entries = tar.exe -tf $zip
    if ($entries -match '(\.build-tools|node_modules|\.tools/|/target/|/bin/Release|\.env$|/obj/|secrets|\.pfx|\.keystore|\.dev\.vars|\.exe$|\.dll$)') { throw 'Unexpected files in archive' }
    & "$PSScriptRoot/write-checksums.ps1" -Directory dist
}
finally {
    Pop-Location
}
