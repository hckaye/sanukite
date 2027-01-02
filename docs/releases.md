# GitHub Releases の検証版

[Releases](https://github.com/hckaye/sanukite/releases) の **Assets** から、お使いの OS のファイルを選びます。通常の動作確認には `Release`、デバッガーを使う場合は `Debug` を使います。どちらも開発中のアプリで、入力すると自動保存します。最初はノートをコピーしたフォルダーで試してください。

## 起動方法と署名

| 対象 | ファイル名の目印 | 起動方法 |
| --- | --- | --- |
| [Windows x64](windows.md) | `Windows-x64` の ZIP | 全体を展開して `desktop\Sanukite.Desktop.exe` を開きます。Release は Native AOT、Debug は .NET ランタイムと PDB を含みます。どちらも配布署名はありません。 |
| [macOS 14 以降](mobile-build.md) | `macOS-universal` の ZIP | 展開して `Sanukite.app` を開きます。Apple Silicon と Intel の両方に対応します。アドホック署名のみで、Developer ID による署名と公証はしていません。macOS が起動を保留することがあります。 |
| [Linux x86_64](linux.md) | `Linux-x64` の tar.gz または Release の deb | Debian 12 と Ubuntu 24.04 では `sudo apt install ./Sanukite-Linux-x64-Release.deb` で導入できます。tar.gz は展開後に `./linux-x64/sanukite-desktop` を実行します。GTK 4.8 以上と GtkSourceView 5 が必要です。 |
| [Android 9 以降](mobile-build.md) | `Android` の APK | arm64-v8a と x86_64 の両方を収録しています。検証用の鍵で署名した「Sanukite Preview」とデバッグ鍵で署名した「Sanukite Debug」を同じ端末に入れられます。 |
| iPhone・iPad 実機（iOS／iPadOS 17 以降） | `iOS-arm64` の IPA | **未署名のため、このままではインストールできません。** 端末に合うプロビジョニングプロファイルと署名が必要です。開発用の Mac があれば、[Xcode でプロジェクトを作り](mobile-build.md)、自分のチームで署名して実行できます。 |
| iPhone・iPad シミュレータ | `iOS-Simulator` の ZIP | Mac で ZIP を展開し、Xcode からシミュレータを 1 台起動します。展開先で下記のコマンドを実行します。 |

```sh
xcrun simctl install booted Sanukite.app
xcrun simctl launch booted app.sanukite
```

Apple 版の Debug 用シンボルは `Sanukite-Apple-Debug-dSYM.zip` に入っています。実機とシミュレータでは同じ名前のファイルでも中身が異なります。ビルドと同じリリースの、該当する環境のものを選んでください。

Android の 2 つのアプリは内部のノートと設定を別々に保存します。ブラウザ認証の戻り先は Release が `app.sanukite.preview.oauth://callback`、Debug が `app.sanukite.preview.debug.oauth://callback` です。どちらにも公式同期の契約や外部サービスの登録情報は含めていません。

ファイルの SHA-256 は同じリリースにある `SHA256SUMS` と照合できます。Windows では `Get-FileHash -Algorithm SHA256 ファイル名`、macOS では `shasum -a 256 ファイル名`、Linux では `sha256sum ファイル名` で求めます。

## 配布ファイルの作成

`apps/android/app/build.gradle.kts` の `versionCode` と `versionName` を次の版に上げ、`docs/release-notes/v<版>.md` に説明を書いて、`main` に入れてから始めます。ほかのファイルの版もここから決まります。

### GitHub でまとめて作る

`main` で [Apple clients](../.github/workflows/apple.yml) と [Release packages](../.github/workflows/release.yml) を続けて起動します。2 つ目には、1 つ目の実行番号を渡します。

```sh
gh workflow run apple.yml --ref main -f only=all -f packages=true
gh workflow run release.yml --ref main -f apple_run=<Apple clients の実行番号>
```

Release packages は Windows、Linux、Android の配布ファイルを作り、それぞれを起動して試します。Linux は [Debian 12 のコンテナー](../scripts/linux-container.sh)でビルドし、できた deb を Debian 12 と Ubuntu 24.04 に入れます。Android は[公開中の版に上書きして起動](../scripts/android-upgrade.sh)します。最後に Apple の配布ファイルを合わせ、`SHA256SUMS` と説明と一緒に GitHub の下書きに載せます。同じ版の古い下書きがあっても、新しい下書きを別に作ります。公開したら、古いほうは削除します。自動では公開しません。両方の試験の結果と、下書きのファイル名とダイジェストを確かめてから公開します。

Android を含めない版は、2 つ目に `-f android=false` を付けます。

Android の鍵は、GitHub の環境 `release` に次の名前で登録します。この環境は `main` からだけ使えるように設定します。

| 名前 | 内容 |
| --- | --- |
| `ANDROID_PREVIEW_KEYSTORE` | 検証用のキーストア（別名 `sanukite-preview`）を Base64 にしたもの |
| `ANDROID_PREVIEW_PASSWORD` | そのキーストアと鍵のパスワード |
| `ANDROID_DEBUG_KEYSTORE` | これまでの Debug 版に署名した `debug.keystore` を Base64 にしたもの |

以下は、同じファイルを手元で作る手順です。

同じソースを使い、PowerShell 7.4 以降でリポジトリのルートから実行します。以下はバージョン `0.1.0-preview.5` の例です。

### Windows と Linux

[Windows の開発環境](windows.md)と [Linux のクロスビルド環境](linux.md)を使います。Linux は 2 種類のビルドが同じ作業ディレクトリを使うので、片方をまとめてからもう片方をビルドします。

```powershell
./scripts/build-windows.ps1 -Configuration Debug
./scripts/build-windows.ps1 -Configuration Release

pwsh -NoProfile -File scripts/linux-cross.ps1
./scripts/package-linux.ps1
pwsh -NoProfile -File scripts/linux-cross.ps1 -Release
./scripts/package-linux.ps1
./scripts/package-deb.ps1 -Version '0.1.0~preview.5'
```

### Android

[Android の開発環境](mobile-build.md)を用意します。検証版の更新には同じ署名鍵を使います。検証用のキーストアで別名 `sanukite-preview` の鍵を選び、鍵とキーストアには同じパスワードを設定します。ストア用の鍵は使いません。

```powershell
./apps/android/build-native.ps1 -WithDebug
./scripts/notices.ps1 -ClientTargets aarch64-linux-android,x86_64-linux-android -Destination apps/android/generated/notices
./apps/android/gradlew.bat -p apps/android --no-daemon -PsanukitePreview=true :app:testDebugUnitTest :app:assembleRelease :app:assembleDebug
$env:SANUKITE_PREVIEW_PASSWORD = Read-Host -MaskInput '検証用キーストアのパスワード'
try {
    ./scripts/package-android.ps1 -KeyStore .tools/preview-signing/preview.p12
} finally {
    Remove-Item Env:SANUKITE_PREVIEW_PASSWORD
}
```

macOS と Linux ではネイティブライブラリの作成に `sh apps/android/build-native.sh --with-debug` を使います。Gradle は `sh apps/android/gradlew -p apps/android` で実行できます。通常のビルドでは `sanukitePreview` を指定せず、従来のアプリ ID `app.sanukite` を使います。

### macOS と iOS

[Apple clients](../.github/workflows/apple.yml) の手動実行で `packages` をオンにします。Xcode と Rust の設定をそろえて Release と Debug を順にビルドし、試験用の招待を用意する前にアプリをまとめます。通常の push やプルリクエストでは配布ファイルを作りません。

```powershell
gh workflow run apple.yml --ref main -f only=all -f packages=true
```

実行結果でビルドと試験を確認し、表示された実行番号を使ってファイルを取得します。前回のファイルが残っている場合は別の場所に保管し、空の `dist/apple` を使います。

```powershell
$run = Read-Host 'Apple clients の実行番号'
gh run download $run -n Sanukite-Apple -D dist/apple
```

ローカルの Mac で作る場合は、[Apple のビルド環境](mobile-build.md)に PowerShell 7.4 以降を追加します。`bash apps/apple/build-native.sh Release` に続けて `bash scripts/package-apple.sh Release` を実行し、両コマンドの引数を `Debug` に替えてもう一度実行します。

### GitHub に掲載するファイル

`./scripts/stage-release.ps1 -Version 0.1.0-preview.5` を実行すると、5 OS のビルドと `SHA256SUMS` が `dist/v0.1.0-preview.5` にそろいます。必要なファイルが欠けている場合や、同じ名前の出力先がある場合は処理を止めます。作成元のコミットと署名の種類を確認し、このディレクトリ内のファイルだけを GitHub のプレリリースに添付します。

配布時の注意点を `tmp/notes.md` に書き、次のように下書きを作ります。GitHub でファイル名とダイジェストを照合してから公開します。

```powershell
$files = (Get-ChildItem -LiteralPath dist/v0.1.0-preview.5 -File).FullName
gh release create v0.1.0-preview.5 --target (git rev-parse HEAD) --draft --prerelease --notes-file tmp/notes.md @files
```
