#requires -Version 7.4
# Packages the existing ELF files from linux-cross.ps1 without running a build.
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot/..").Path
$dist = Join-Path $root 'dist/linux-x64'
$archive = Join-Path $root 'dist/Sanukite-Linux-x64.tar.gz'
$programs = @('sanukite-desktop','sanukite','sanukite-plugin','sanukite-server')
$documents = @('README.txt','linux.md','server-run.md','LICENSE','LICENSE-APACHE','THIRD-PARTY-NOTICES.txt')
& "$PSScriptRoot/notices.ps1" -Linux -Destination $dist
Copy-Item -LiteralPath "$root/docs/linux.md","$root/docs/server-run.md" -Destination $dist -Force
@'
Sanukite Linux x86_64 開発版

Linux 向けにクロスビルドした未署名のバイナリです。
Debian 12 の仮想環境で起動と基本操作を確認しました。実機での動作は未検証です。
初回はバックアップ済みの Vault のコピーでお試しください。

GTK 4.8 以上と GtkSourceView 5 が必要です。同期の認証情報を保管するには
libsecret-tools とロック解除済みの Secret Service、外部拡張には bubblewrap を使います。

展開先の linux-x64 ディレクトリで ./sanukite-desktop を実行してください。
./sanukite は CLI、sanukite-plugin は同じディレクトリに置く拡張ホストです。
自前同期を利用する場合のみ ./sanukite-server を別途起動します。
操作方法は linux.md と server-run.md を参照してください。

ライセンスは LICENSE、LICENSE-APACHE、THIRD-PARTY-NOTICES.txt を参照してください。
システムの共有ライブラリは同梱していません。
'@ | Set-Content -LiteralPath "$dist/README.txt" -Encoding utf8NoBOM

$output = [IO.File]::Create($archive)
try {
    $gzip = [IO.Compression.GZipStream]::new($output,[IO.Compression.CompressionLevel]::Optimal)
    $tar = [System.Formats.Tar.TarWriter]::new($gzip)
    try {
        foreach ($file in $programs + $documents) {
            $entry = [System.Formats.Tar.UstarTarEntry]::new('RegularFile',"linux-x64/$file")
            $entry.Mode = [IO.UnixFileMode]$(if ($file -in $programs) { 493 } else { 420 }) # 0755 / 0644
            $stream = [IO.File]::OpenRead((Join-Path $dist $file))
            try {
                $entry.DataStream = $stream
                $tar.WriteEntry($entry)
            } finally { $stream.Dispose() }
        }
    } finally { $tar.Dispose() }
} finally { $output.Dispose() }
Get-FileHash -LiteralPath $archive -Algorithm SHA256
