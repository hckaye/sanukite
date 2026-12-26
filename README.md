# Sanukite

普通の Markdown フォルダーをそのまま Vault として開くネイティブのノートアプリです。アカウントなしで読み書きでき、同期先は Vault ごとに選べます。編集画面と Markdown プレビューに Electron や WebView を使いません。

**[検証版をダウンロード](https://github.com/hckaye/sanukite/releases)**　Windows、macOS、Linux、iOS／iPadOS、Android 向けに Release と Debug を用意しています。動作を試すには Release を選び、最初は実験用の Vault か既存フォルダーのコピーをお使いください。iPhone と iPad の実機用 IPA には署名が必要です。Mac で試す場合はシミュレータ用 ZIP を選べます。[各 OS での起動方法と署名の状態](docs/releases.md)

[開発の引き継ぎ](HANDOFF.md) ｜ [検証結果と未達項目](docs/verification.md) ｜ [操作比較の手順](docs/ux-study.md) ｜ [開発計画](PLAN.md) ｜ [ビルドと CI](docs/ci.md) ｜ [ライセンス](LICENSE)

![Windows 編集画面。左にノート一覧、中央に Markdown、右に見出しとバックリンク](docs/images/windows-preview.png)

[同じノートの閲覧画面](docs/images/windows-reading.png) ｜ [検索結果から本文に移動した画面](docs/images/windows-search.png)　いずれも WinUI アプリが試験用のノートを表示した画面です。

## まず書いてみる

1. Windows のビルド済み ZIP がある場合は、全体を展開して `windows-x64/desktop/Sanukite.Desktop.exe` を開きます。[ビルド環境](docs/windows.md#ビルド)がある場合は、PowerShell 7.4 以降でリポジトリ直下から `./scripts/build-windows.ps1` を実行します。標準は Native AOT 版です。
2. 左上で Vault を開きます。Ctrl+N でノートを作り、Ctrl+O で検索します。Ctrl+PageUp と Ctrl+PageDown で前後の 50 件に移動できます。`[[ノート名]]` で別のノートへリンクできます。Ctrl+E で閲覧と編集、F11 で集中モードを切り替えます。
3. Ctrl+P でコマンドを開きます。「過去の版」から別のノートに復元できます。拡張を試すには「・資料を読む」を選び、「中黒の箇条書きを Markdown に変換」を実行して変更を確認します。
4. 右下の保存状態から同期先を選びます。新しく接続するときは両側のファイル数と容量、同名ファイルを確認してから送受信を開始します。OS が同期しているフォルダーを開いた場合は別の同期方式を重ねないでください。外部事業者との接続にはアプリ登録や認証が必要です。

削除したノートは、コマンドの「削除・移動前のノートを復元」から探せます。この端末に残っている本文を確認し、元の場所か新規メモに復元します。名前や場所を変えたノートも以前の名前で一覧に出ます。移動先のファイルはそのまま残ります。

| 環境 | 実装 | 手順と制限 |
| --- | --- | --- |
| Windows x64 | WinUI 3・RichEditBox、Rust DLL | [ビルドと操作](docs/windows.md) |
| Linux x86_64 | GTK 4・GtkSourceView 5、Rust | [ビルドと操作](docs/linux.md) |
| Android | Kotlin・Compose・EditText、SAF | [ビルドと外部フォルダー](docs/mobile-build.md) |
| iPhone・iPad・Mac | SwiftUI、UIKit または AppKit、Files | [Xcode プロジェクト生成](docs/mobile-build.md) |

## 同期を選ぶ

- **自前 Server**　[単体版](docs/server-run.md)の展開先か、Windows アプリ同梱の `windows-x64` を PowerShell で開き、`.\sanukite-server.exe` を実行します。LAN 内で表示された使い切りの招待を接続先に貼り付けます。2 台目は `.\sanukite-server.exe pair` で再発行します。[登録方法](docs/server-run.md#登録方法を選ぶ)は起動時に選べます。`--auth qr,pin` で QR と PIN、`--auth oidc --oidc-config ./oidc.json` で OIDC を許可します。端末の追加を止めたい場合は `--auth closed` で再起動します。管理者は本文を読めます。[起動・失効・バックアップ手順](docs/server-run.md)
- **外部同期**　[Dropbox、非公開 GitHub、OneDrive、Google Drive、Box](docs/providers.md) の接続コードがあります。各社の実アカウントでの動作は未確認です。Google Drive の既存ファイルは保護のため自動上書きを避けます。Box の認可には中継が必要です。iCloud は対応 OS が提供するフォルダー経由です。
- **公式 Sanukite Sync**　[開発用のサービス](services/sync)をローカルで試験できます。[ブラウザと QR でのログイン](docs/official-sync-run.md#公式アカウントとqrログイン)、端末側の暗号化、決済照合、履歴、バックアップと隔離復元を扱います。[販売前の設定と採算判定](docs/official-sync-run.md)に従い、新規販売は無効です。モバイルの広告削除は別の買い切り商品です。

## AI と拡張

[Vault 内の HTML アプリ](docs/vault-apps.md) として、Vault に置いた HTML をタブに表示し、ソースの編集に切り替えられます。Windows と Linux では、利用者が許可した版に限って JavaScript を実行します。アプリが読めるのは利用者が選んだノートだけで、変更は差分を確認して承認するまで保存しません。Mac、iPhone、iPad、Android ではスクリプトを実行せず、表示とソースの編集だけを行います。動作を確認したのは Windows、仮想環境の Linux、Android のエミュレータです。Apple 向けは CI でビルドし、シミュレータの試験で、スクリプトを止める応答とソースの保存を確かめました。画面への描画は確かめていません。Ubuntu 24.04 では [AppArmor のプロファイル](docs/linux.md#ubuntu-2404-の-apparmor-プロファイル)が必要です。OS ごとの確認状況は[実装の状況](docs/vault-apps.md#実装の状況)にまとめています。

PC の AI パネルで **Codex、Claude Code、Gemini CLI** を選びます。利用する CLI を別途インストールして認証してください。依頼、回答の続き、停止、選択範囲の変更提案を扱います。「アプリ作成」を有効にして依頼すると、回答に含まれる HTML・CSS・JavaScript を差分で確認してから保存できます。CLI が対象のノートを外部に送信する場合があります。信頼する Vault で送信先と入力範囲を確認してください。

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
