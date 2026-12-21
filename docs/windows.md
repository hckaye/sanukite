# Windows デスクトップ

[全体計画](../PLAN.md) ｜ [Rust 接続仕様](bridge.md) ｜ [クライアント公開条件](clients.md)

Windows x64 用の未署名開発版。WinUI 3 の RichEditBox を使う。初回起動ではユーザーフォルダーの Sanukite に空の Vault を用意する。本文を入力するまで Markdown ファイルは作らない。起動時、前回の保存先は UI 構築と並行して開く。編集欄の準備からさらに 180 ms 待っても復帰しないときや、フォルダーを開けないときは `%LOCALAPPDATA%\Sanukite\Desktop\オフラインメモ` に同期しない新規メモを開く。遅れて返った内容でメモを置き換えない。左上からフォルダーを開くか、起動引数に既存 Vault のパスを指定する。

## ビルド

Windows の PowerShell 7.4 以降でリポジトリ直下から実行する。標準ビルドには Rust、.NET 10 SDK、[Native AOT の前提条件](https://learn.microsoft.com/en-us/dotnet/core/deploying/native-aot/)を満たす MSVC の C++ ビルドツールと Windows SDK を使う。実行ファイルと同じフォルダーに Rust コアと拡張用の別プロセスを配置するため、先に Rust をビルドする。

配布候補の作成・起動試験・AI 接続のオフライン試験・ライセンス収集・ZIP 化までをまとめて実行するには `./scripts/build-windows.ps1` を使う。次はアプリだけをビルドする手順。

```powershell
cargo build --release -p sanukite --lib --bin sanukite-plugin
dotnet publish apps/windows -c Release -r win-x64 --self-contained true -p:WindowsAppSDKSelfContained=true -p:PublishAot=true -p:OptimizationPreference=Speed -o .tools/winui/desktop
./apps/windows/Smoke.ps1 -Desktop .tools/winui/desktop
./.tools/winui/desktop/Sanukite.Desktop.exe
```

標準ビルドは WinUI の Native AOT 版。出力先は `dist/windows-x64` と `dist/Sanukite-Windows-x64.zip`。`-NativeAot` を指定した場合も同じ場所に出力する。前の出力はビルド時に `.tools/publish-*/previous` に保持し、手元の設定ファイルを配布物に混ぜない。複合 ReadyToRun 版を作る場合は `./scripts/build-windows.ps1 -NativeAot:$false` を使う。作業環境向けの `-PortableLLVM` では ReadyToRun を既定にする。両方式の比較は[検証記録](verification.md)を参照。

標準ビルドを作成した後、別の PowerShell プロセスで次を実行すると同じ Rust バイナリで ReadyToRun 版を追加作成して比較できる。0 件と 1 件は索引更新後のメモリを各 1 回測る。1 万件は同じ Vault で先に起動する版を交互に替え、各 20 回の入力受付時間と最終回のメモリ、検索、長文更新を記録する。`treeWorkingSetAfterIndex` は本体とその時点で生きている子孫プロセスのワーキングセット合計（バイト）。共有ページは重複して数える。非表示起動なので画面表示や IME まで含む合否は判定できない。

```powershell
./scripts/publish-windows.ps1 -NativeAot:$false -SideBySide
./scripts/measure-windows.ps1 -CompareMemory -Desktop dist/windows-x64-r2r/desktop,dist/windows-x64/desktop
```

Rust の出力を別の場所にするときは `-p:NativeDir=絶対パス` を指定する。WinUI の XBF、PRI とランタイムを含め、配布試験にはディレクトリ一式を使う。実アプリでのスモーク試験は一時 Vault を使い、通常のセッションを復元しない。テストには日本語・絵文字・末尾改行の往復、保存、検索、リンク、閲覧、ライブ表示中の Undo・Redo と未変更状態の維持、ローカル画像と外部画像の扱い、提案と取り消し、AI 選択肢と CLI の検出、外部変更と競合下書きが含まれる。AI に実際の依頼は送らない。

`Smoke.ps1` に `-Preview` を追加すると、テスト用のノートだけを表示した XAML を `.tools/windows-preview.png`、`.tools/windows-reading.png`、`.tools/windows-search.png` に書き出す。デスクトップ全体や個人の Vault は取得しない。

## 操作

| 操作 | キー |
| --- | --- |
| 新規、保存、名前や場所の変更 | Ctrl+N、Ctrl+S、F2 |
| 検索、コマンド、閉じる | Ctrl+O、Ctrl+P、Ctrl+W |
| 検索結果の前後 50 件 | Ctrl+PageUp、Ctrl+PageDown |
| リンク挿入、移動、戻る | Ctrl+K、Ctrl+Enter、Alt+左 |
| 閲覧切替、分割表示、集中、サイドバー | Ctrl+E、Ctrl+Shift+E、F11、Ctrl+B |
| AI パネル | Ctrl とバッククォート |

検索はノート名と別名の一致を先に表示し、その後に本文の一致を表示する。日本語の変換中は結果を入れ替えない。確定した語が 3 文字以上ならすぐに検索し、1〜2 文字の部分一致検索には 35 ms の待機を入れる。[本文の検索結果](images/windows-search.png)は語の近くから抜粋し、同名のノートはフォルダー名で区別できる。検索結果からノートを開き、Alt+左で戻ると同じページの候補に戻る。

初回の編集モードはライブプレビュー。以前に保存した設定があればそちらを使う。タブ列右のメニューで表示モードを選ぶ。Ctrl+E で閲覧を解除すると、元の編集モードに戻る。

| モード | 操作と表示 |
| --- | --- |
| 編集 | Markdown 原文をそのまま編集する。 |
| ライブプレビュー | 本文中の見出し、強調、リンク、タグ、チェック項目などを整形する。カーソルや選択範囲がある行は記号を含めた原文で編集する。 |
| 左右に分割 | 原文とプレビューを左右に並べる。ウィンドウが狭いときは編集欄を優先する。 |
| 閲覧 | 原文の編集欄を隠し、整形した文書を表示する。 |

ライブ表示のチェックボックスはタップで切り替えられる。編集行では Ctrl+Enter を使う。リンク上ではリンクへの移動が優先される。変更は Ctrl+Z で取り消せる。

ライブ表示は RichEditBox が返す文字範囲の位置に WinUI のテキストを重ねる。編集欄の文字書式を直接変更すると Undo に残るため、表示用の書式を編集履歴から分離した。変換中は装飾を止める。Rust で解析した位置は文書の版ごとにバックグラウンドで UTF-16 へ変換して並べる。スクロール時は表示位置から二分探索で最大 120 件を取り出し、折り返した範囲や長い範囲など、収まらない場合は原文を表示する。

日本語を含む長いノートでは、編集欄への読み込み用に本文を UTF-16 の数値と改行・タブだけで表現し、読み込んだ内容を原文と照合する。記号を含むノート内のテキストを直接 RTF として扱うことはない。一致しなければプレーンテキストで読み直す。保存形式は通常の Markdown。本文を編集すると、表示と保存に共用していた直前の原稿を破棄し、新しい版を使う。

入力中に別の版が保存された場合は下書きから別のノートに退避できる。添付は Vault の「添付」フォルダーにコピーする。閲覧と分割では `![[添付/写真.jpg]]` など、Vault 内の PNG と JPEG を最大 8 枚まで表示する。対象は 5 MiB 未満、各辺 8,192 ピクセル以下、総画素数 1,600 万以下。長辺を最大 960 ピクセルに縮小して表示する。外部画像の URL にはアクセスしない。読み込めない画像は元の記述を残す。

コマンドの「過去の版」で、端末の履歴と接続中の Sanukite Sync の履歴から選び、確認した版を別のノートに復元できる。

チェックリストを選んで Ctrl+P から「選択範囲の未完了タスク」を開くと、未完了の項目と選択範囲内の行番号を最大 100 件表示する。本文は変更しない。「拡張」からも実行できる。

「変更」から MCP・拡張の提案を提案元別に比較し、反映したいノートを選んで承認・却下する。再起動後も「承認履歴」で作成順に直近 50 件の承認済み提案を確認できる。変更後に手編集があればそのノートの取り消しを保留し、元の版を別名保存できる。「拡張」で外部拡張のフォルダーと権限を確認する。外部拡張を停止するには環境変数 `SANUKITE_SAFE_MODE` を設定して起動する。

## PC 共通の AI パネル

Windows と Linux では「AI」から **Codex、Claude Code、Gemini CLI** を選ぶ。CLI は利用者が事前に導入・ログインする。現在の Vault で動作し、依頼と参照したノートを外部に送信する可能性がある。送信を明示的に実行してから CLI を起動する。送信中は停止ボタンを使える。会話の続きは CLI がセッション ID を返した場合に利用できる。

回答をノートに使いたい場合は、本文を選択し、直前の応答の「選択範囲に置換を提案」で差分を確認する。承認するまでこの置換は保存しない。CLI 自身のファイル操作や外部エディタからの保存にはこの承認は適用されない。

## 保存・同期

セッションと画面設定はローカルの `%LOCALAPPDATA%\Sanukite\Desktop` に保持する。同期の認証情報は現在の Windows ユーザーに限定した DPAPI で保護する。同期先は右下の保存状態から選ぶ。自前 Server は管理者から直接取得した招待文字列を貼り付ける。OS の同期済みフォルダーは OS またはプロバイダー側で管理する。アプリで解除しても OS の設定は変わらない。

アプリからの新しい接続では「同期する内容を確認」で端末と同期先の件数・容量、同名ファイルの例を比べる。空の同期先には「送信して開始」、空の端末には「受信して開始」、両方にデータがあれば「統合して開始」を選ぶ。「後で」を選んだ場合は再起動後も送受信を保留する。保存状態から再度確認できる。

接続後は、送信待ち、下書き、競合のあるファイルを最大 50 件まで確認できる。解除後も端末内のファイルは残る。接続先の端末登録やアクセス権は別途取り消す。公式 Sync の自動更新を止めるには購入元で解約する。

各社 API は開発者登録済みのアプリで検証する試験機能。[登録設定](providers.md)のあるサービスは保存先を選択して認証する。未設定の場合はクライアント ID、同期先、必要に応じて登録済みのリダイレクト URI を入力する。認証用のブラウザーを開き、登録済みの `http://127.0.0.1:47838/callback` などのループバック IP（IPv6 は `[::1]`）への応答を最長 3 分間待つ。ポートとパスは登録内容に合わせる。HTTPS・独自スキームの場合は転送先 URL を貼り付ける。GitHub では表示されたコードを公式の認証画面に入力してから戻る。Box のトークン交換には利用者が信頼するブローカーが必要。資格情報や招待を第三者と共有しない。

## PC 共通の公式 Sync 接続

通常の起動では運営者用の接続を表示しない。試験時は環境変数 `SANUKITE_OFFICIAL_CONFIG` に信頼する運営者の JSON ファイルへの絶対パスを設定する。Vault 外に保管し、クライアントの秘密鍵やパスワードを入れない。次は書式例で、接続できるサービスを示すものではない。

```json
{
  "endpoint": "https://sync.example.org",
  "sales_enabled": false,
  "oidc": {
    "authorize_url": "https://id.example.org/authorize",
    "device_url": "https://id.example.org/device/code",
    "verification_origin": "https://id.example.org",
    "audience": "https://sync.example.org",
    "token_url": "https://id.example.org/token",
    "client_id": "registered-desktop-app",
    "redirect_uri": "http://127.0.0.1:47838/callback",
    "scope": "openid offline_access"
  }
}
```

同期先で Sanukite Sync を選んで Vault 番号と復旧キーを指定する。新規 Vault のみ空欄でキーを生成し、独立した安全な場所に保管する。認証後に契約と容量の確認、購入の復元、解約用ポータル、アカウント削除が可能。新規販売は `sales_enabled` が明示的に有効でサービス側でも許可されている場合だけを想定する。販売開始には[採算・運用条件](official-sync.md)と配布条件の確認が別途必要。

## 残る検証

入力中の外部変更、IME 再変換、OS の読み上げ、テーマ・文字倍率、プロバイダーのライブ認証、公式課金と復元、各 AI との実対話、長文・多数ノートでの性能、利用者評価は別に確認する。F2 で改名すると参照先が特定できたリンクの変更を提案する。提案は「変更」で確認する。QR カメラ読取、ストア配布、署名は未対応。
