#requires -Version 7.4
# Packages the existing ELF files from linux-cross.ps1 without running a build.
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot/..").Path
$dist = Join-Path $root 'dist/linux-x64'
$profile = (Get-Content -LiteralPath "$dist/.cargo-profile" -Raw).Trim()
if ($profile -notin 'debug','release') { throw 'Run linux-cross.ps1 first.' }
$suffix = if ($profile -eq 'debug') { '-debug' } else { '' }
$archive = Join-Path $root "dist/Sanukite-Linux-x64$suffix.tar.gz"
$programs = @('sanukite-desktop','sanukite','sanukite-plugin','sanukite-server')
$documents = @('README.txt','linux.md','server-run.md','sanukite.apparmor','LICENSE','LICENSE-APACHE','THIRD-PARTY-NOTICES.txt')
& "$PSScriptRoot/notices.ps1" -Linux -Destination $dist
Copy-Item -LiteralPath "$root/docs/linux.md","$root/docs/server-run.md","$root/apps/linux/sanukite.apparmor" -Destination $dist -Force
@'
Sanukite Linux x86_64 開発版

Linux 向けにクロスビルドした未署名のバイナリです。
Debian 12 と Ubuntu 24.04 の仮想環境で起動と基本操作を確認しました。実機での動作は未検証です。
初回はバックアップ済みの Vault のコピーでお試しください。

GTK 4.8 以上と GtkSourceView 5 が必要です。同期の認証情報を保管するには
libsecret-tools とロック解除済みの Secret Service、外部拡張には bubblewrap を使います。
HTML アプリの表示には WebKitGTK 6.0（libwebkitgtk-6.0-4）を使います。
スペルチェックには libenchant-2-2 と、hunspell-en-us などの辞書を使います。

Ubuntu 24.04 で外部拡張と HTML アプリを使うには、先に AppArmor のプロファイルを入れます。
このディレクトリで次を実行してください。詳しくは linux.md にあります。
  sed "s#@DIR@#$PWD#" sanukite.apparmor | sudo tee /etc/apparmor.d/sanukite > /dev/null
  sudo apparmor_parser --replace /etc/apparmor.d/sanukite

展開先の linux-x64 ディレクトリで ./sanukite-desktop を実行してください。
./sanukite は CLI、sanukite-plugin は同じディレクトリに置く拡張ホストです。
自前同期を利用する場合のみ ./sanukite-server を別途起動します。
操作方法は linux.md と server-run.md を参照してください。

ライセンスは LICENSE、LICENSE-APACHE、THIRD-PARTY-NOTICES.txt を参照してください。
システムの共有ライブラリは同梱していません。
'@ | Set-Content -LiteralPath "$dist/README.txt" -Encoding utf8NoBOM

& "$PSScriptRoot/write-targz.ps1" -Archive $archive -Dist $dist -Prefix 'linux-x64' -Programs $programs -Documents $documents
