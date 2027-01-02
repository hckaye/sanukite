# Sanukite

Sanukite は Markdown ファイルをフォルダーごと開いて使うノートアプリです。アカウントは不要です。フォルダーを「保管庫」と呼び、同期先は保管庫ごとに選べます。編集とプレビューには各 OS のネイティブ部品を使います。

**[検証版をダウンロード](https://github.com/hckaye/sanukite/releases)**　Windows、macOS、Linux、iOS／iPadOS 向けに Release と Debug を用意しています。Android 版は [preview.4](https://github.com/hckaye/sanukite/releases/tag/v0.1.0-preview.4) が最新です。動作を試すには Release を選び、最初は新しい保管庫か既存フォルダーのコピーをお使いください。iPhone と iPad の実機用 IPA には署名が必要です。Mac で試す場合はシミュレータ用 ZIP を選べます。[各 OS での起動方法と署名の状態](docs/releases.md)

[開発の引き継ぎ](HANDOFF.md) ｜ [検証結果と未達項目](docs/verification.md) ｜ [操作比較の手順](docs/ux-study.md) ｜ [開発計画](PLAN.md) ｜ [ビルドと CI](docs/ci.md) ｜ [ライセンス](LICENSE)

![編集画面。左にノート一覧、中央に書いたその場で整う Markdown、右に見出しとバックリンク](docs/images/linux-preview.png)

Linux 版の画面です。[Windows の編集画面](docs/images/windows-preview.png) ｜ [閲覧画面](docs/images/windows-reading.png) ｜ [検索](docs/images/windows-search.png) ｜ [Android](docs/images/android-preview.png) ｜ [iPhone](docs/images/iphone-preview.png) ｜ [Mac](docs/images/mac-preview.png)　どれも試験用のノートです。[ほかの画面](https://github.com/hckaye/sanukite/tree/screens)も、CI で撮ったものを見られます。

## 基本操作

- ファイル一覧のノートやフォルダーを右クリックすると、その項目の操作を選べます。スマートフォンでは長押しします。フォルダーの削除は空のときだけです。
- [設定](docs/images/windows-settings.png)で表示言語をシステム設定、日本語、英語から選べます。本文のフォントと文字サイズ、ライト・ダークの切り替えにも対応しています。
- 新しいノートは、最初の行を書き終えるとその行がファイル名になります。名前は後から「名前を変更」で変えられます。
- `[[ノート名]]` を開くと、そのノートに移ります。リンク先がなければ、作成する前にファイル名を確認できます。
- 「今日のノートを開く」で、その日のノートを開きます。初期設定では保管庫直下の `YYYY-MM-DD.md` を使います。保存先、日付の書式、新規作成時のテンプレートは保管庫ごとに変更できます。
- 「テンプレートを挿入」で、指定したフォルダーのノートを選べます。初期設定では `Templates` と `テンプレート` を探し、どちらも空なら全ノートが候補になります。`{{title}}` は挿入先のノート名、`{{date}}` と `{{time}}` は端末の日付と時刻に置き換わります。
- 「タグ」でノートを絞り込めます。`tag:#仕事` や `task-todo:見積`、`[期限:2026-12-31]` でも検索できます。「プロパティ」でノート先頭の項目を編集できます。
- 「グラフ」でノート同士のつながりをたどれます。バックリンク欄の「リンクのない言及」を開くと、ほかのノートの本文からノート名と別名を探せます。閲覧時には `![[ノート名#見出し]]` の位置に該当する節が表示されます。
- 閲覧では、表、数式、[色分けした枠（コールアウト）](docs/clients.md#コールアウト)、コードの色も整えて表示します。「PDF に書き出す…」で、同じ形の PDF を作れます。

Windows と Linux では Ctrl+N で新しくノートを作り、Ctrl+O で名前や別名からノートを開けます。保管庫全体の検索は Ctrl+Shift+F、本文の検索は Ctrl+F、置換は Ctrl+H です。Ctrl+P でコマンドを開けます。Windows では Ctrl+G でグラフも開けます。削除や移動の前のノートを探すには「削除したノートを復元」を選びます。端末に残っている内容を確認し、元の場所か別のノートに復元できます。残したくない場合は、同じ画面の「完全に消去」で、この端末の履歴と下書きから消せます。同期先やほかの端末の履歴、バックアップは消えません。

| 環境 | 実装 | 手順と制限 |
| --- | --- | --- |
| Windows x64 | WinUI 3・RichEditBox、Rust DLL | [ビルドと操作](docs/windows.md) |
| Linux x86_64 | GTK 4・GtkSourceView 5、Rust | [ビルドと操作](docs/linux.md) |
| Android | Kotlin・Compose・EditText、SAF | [ビルドと外部フォルダー](docs/mobile-build.md)、[使い方](docs/android.md) |
| iPhone・iPad・Mac | SwiftUI、UIKit または AppKit、Files | [Xcode プロジェクト生成](docs/mobile-build.md)、[使い方](docs/apple.md) |

## 同期を選ぶ

- **自前 Server**　[単体版](docs/server-run.md)の展開先か、Windows アプリ同梱の `windows-x64` を PowerShell で開き、`.\sanukite-server.exe` を実行します。LAN 内で表示された使い切りの招待を接続先に貼り付けます。2 台目は `.\sanukite-server.exe pair` で再発行します。[登録方法](docs/server-run.md#登録方法を選ぶ)は起動時に選べます。`--auth qr,pin` で QR と PIN、`--auth oidc --oidc-config ./oidc.json` で OIDC を許可します。端末の追加を止めたい場合は `--auth closed` で再起動します。管理者は本文を読めます。[起動・失効・バックアップ手順](docs/server-run.md)
- **外部同期**　[Dropbox、非公開 GitHub、OneDrive、Google Drive、Box](docs/providers.md) の接続コードがあります。各社の実アカウントでの動作は未確認です。Google Drive では、ほかの端末の変更を上書きしないよう版を確かめてから更新し、削除はゴミ箱へ移します。Box の認可には中継が必要です。iCloud は対応 OS が提供するフォルダー経由です。
- **公式 Sanukite Sync**　[開発用のサービス](services/sync)をローカルで試験できます。[ブラウザと QR でのログイン](docs/official-sync-run.md#公式アカウントとqrログイン)、端末側の暗号化、決済照合、履歴、バックアップと隔離復元を扱います。[販売前の設定と採算判定](docs/official-sync-run.md)に従い、新規販売は無効です。モバイルの広告削除は別の買い切り商品です。

## AI と拡張

[Vault 内の HTML アプリ](docs/vault-apps.md) として、Vault に置いた HTML をタブに表示し、ソースの編集に切り替えられます。Windows と Linux では、利用者が許可した版に限って JavaScript を実行します。アプリが読めるのは利用者が選んだノートだけで、変更は差分を確認して承認するまで保存しません。Mac、iPhone、iPad、Android ではスクリプトを実行せず、表示とソースの編集だけを行います。動作を確認したのは Windows、仮想環境の Linux、Android のエミュレータです。Apple 向けは CI でビルドし、シミュレータの試験で、スクリプトを止める応答とソースの保存を確かめました。画面への描画は確かめていません。Ubuntu 24.04 では [AppArmor のプロファイル](docs/linux.md#ubuntu-2404-の-apparmor-プロファイル)が必要です。OS ごとの確認状況は[実装の状況](docs/vault-apps.md#実装の状況)にまとめています。

PC の [AI パネル](docs/clients.md#pc-の-ai-パネル)で **Codex、Claude Code、Gemini CLI、OpenAI 互換 API** を選べます。パネル内でモデルと、対応するモデルでは推論量を切り替えられます。CLI は事前にインストールと認証が必要です。互換 API は接続先の URL とモデル ID を指定します。API キーは既定で保存しません。Windows では、希望する場合だけ暗号化してこの PC に保存できます。Mac では、希望する場合だけキーチェーンに保存できます。iPhone と iPad の [AI パネル](docs/apple.md#ai-パネル)では互換 API だけを使えます。

回答は本文の選択範囲と比較できます。「アプリ作成」で受け取った HTML・CSS・JavaScript は、差分を確認してから保存できます。

PC では拡張や MCP から届いた提案を提案元ごとに確認し、ノートを選んで一括承認・却下できます。承認済みの変更を取り消すときは、その後に編集したノートを保護します。

外部の CLI からは `sanukite` を PATH に置き、以下のように登録します。サーバーは既定で読み取り専用です。[3 種の CLI の登録例と承認範囲](docs/clients.md)を参照してください。

```sh
sanukite register work "/absolute/path/to/Vault"
gemini mcp add sanukite sanukite mcp --vault work
```

拡張は JavaScript に統一しています。[箇条書きの変換](plugins/markdown-list/)と[未完了タスクの一覧](plugins/task-list/)を同梱しています。権限や作り方は[プラグイン仕様](docs/plugins.md)を参照してください。PC の外部拡張とスマホの同梱拡張では許可範囲が異なります。

## ソースから試す

Rust stable と各 OS のネイティブ C/C++ ビルド環境を用意します。対象環境により libclang が必要です。

```sh
cargo test --workspace --locked --all-targets
cargo build --locked --release -p sanukite-server
cargo build --locked --release -p sanukite --lib --bins
cargo run --locked --release -p sanukite --example perf
```

[共通コアの呼び出し](docs/bridge.md) ｜ [同期方式](docs/sync.md) ｜ [課金の検証](docs/billing-setup.md) ｜ [復元手順](docs/backup-recovery.md)

Windows ビルドには `./scripts/build-windows.ps1`、Linux のクロスビルドには `./scripts/linux-cross.ps1 -Release` を使います。開発版ソースをまとめるには PowerShell 7.4 以上で `./scripts/package-source.ps1` を実行します。`dist/Sanukite-Source.zip` と各アーカイブの `dist/SHA256SUMS` を出力します。

共通コア、デスクトップ、Server、CLI と SDK は [Apache-2.0](LICENSE-APACHE) です。Android と iOS のモバイル固有コードは[ストア配布許可制のライセンス案](LICENSE-MOBILE)を分けています。適用範囲、権利者と配布前の確認事項は [配布方針](docs/distribution.md)と [LICENSE](LICENSE) にあります。
