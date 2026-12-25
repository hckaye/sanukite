# Android ・ iPhone ・ iPad ・ macOS 版のビルドと確認

[実装計画](../PLAN.md) ｜ [共通コアの接続仕様](bridge.md) ｜ [同期先とデータ保護](sync.md) ｜ [課金とライセンス](distribution.md)

端末に通常の Markdown を保存し、ビルド時に生成した UniFFI 経由で Rust コアを呼び出す。ノート一覧、本文、検索、リンク、見出し、履歴、変更提案の承認、競合解決はネイティブ UI で操作する。チェックリストを含む範囲を選び、同梱の未完了タスク一覧を実行すると、選択内の行番号とタスクを最大 100 件表示する。閉じても本文には影響しない。初期状態では外部 API の登録、公式契約、広告配信を必要としない。

### HTML アプリとソース

Vault 管理の画面にある「HTML アプリとソース」、またはノート内のリンクから、Vault に置いた HTML を表示できる。「表示／ソース」でソースの編集に切り替え、保存する。Android、iPhone、iPad、Mac のどれでもページの JavaScript は実行しない。スクリプトの実行を端末の設定で有効にする方法はない。ページは外部と通信しない。

- **Android**　システム WebView を JavaScript 無効で使う。ページからの要求にはすべてアプリが応答し、スナップショットにないファイルと外部の URL には 404 を返す。ネットワーク読み込みも WebView の設定で止めている。
- **iPhone・iPad・Mac**　WKWebView に専用スキームでファイルを渡す。専用スキームと `data:` 以外の要求を止めるコンテンツルールを読み込めたときだけ表示する。

[制約と確認状況](vault-apps.md#実装の状況)。Android は API 36 のエミュレータで表示を確かめた。Apple 向けは CI でビルドし、iPhone と iPad のシミュレータで XCTest が通った。WKWebView への描画は試験していない。

### ノートを探す・戻る・復元する

- 前回のノートがあれば最初にそのファイルを開く。全件の一覧と索引は入力可能になってからバックグラウンドで読み込む。ノートの移動や通常の上書き保存では全件再走査を行わない。ファイル一覧の更新ボタンで再取得できる。
- 検索欄ではノート名、別名、本文を検索できる。検索語が変わると前の検索を Rust 側でも中断する。結果を開くと、検索語が本文にそのまま含まれる場合は最初の一致箇所を選択する。「戻る」で元の選択範囲とスクロール位置、検索語、候補一覧に戻る。戻り先のノートが削除されていれば、その前に開いていたノートに戻る。Android は一覧のスクロール位置、Apple 版は開いた候補を目印にする。検索履歴はその Vault を開いている間だけ保持する。
- 「ノートの操作」で名前を変更すると、参照先を特定できるリンクがほかのノートにある場合は更新案が開く。リンクは、承認したノートだけが変わる。
- `[[` の入力後は、開いているノートの見出し、別名、ファイル名から最大 5 件を表示する。長文では表示範囲とその周辺を優先して装飾する。
- Android・iOS の「ライブ」ではタスクリストの `[ ]` と `[x]` をタップで切り替える。日本語の未確定入力中や変更後の解析待ちには反応しない。「閲覧」では下線のある内部リンクをタップして開く。相対パスは現在のノートのフォルダを基準にし、`[[ノート#見出し]]` で指定した見出しへ移動する。同名候補は一覧で選べる。
- 公式同期に接続した場合は「ノートの操作 → Sanukite Sync の履歴」で日付と版を確認する。1 回に最大 64 件を取得し、選んだ版だけを復号する。プレビューは冒頭のみの場合も「新規メモとして復元」で全文を保存する。削除を記録した版は以前の版を選び直す。閉じた後や Vault を変更した後に届いた結果で現在のノートを書き換えない。

## Android

[Android プロジェクト](../apps/android/) は Kotlin、Compose、EditText と Span を使用。Android 9 以降、arm64-v8a と x86_64 がビルド対象。Android SDK Platform 36、対応する Build Tools と NDK、JDK 17 または 21、Rust、cargo-ndk、libclang が必要。開発機に合わせて `ANDROID_HOME`、`ANDROID_NDK_HOME`、`JAVA_HOME`、必要なら `LIBCLANG_PATH` を設定する。

リポジトリのルートから PowerShell で実行する。

```powershell
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk --locked
./apps/android/build-native.ps1
Set-Location apps/android
./gradlew.bat :app:testDebugUnitTest :app:assembleDebug
./gradlew.bat :app:connectedDebugAndroidTest
```

macOS・Linux では `sh apps/android/build-native.sh` と `sh gradlew` を使う。ホスト向けライブラリから Kotlin コードを生成し、各 ABI 向け `libsanukite.so` を [アプリのビルド設定](../apps/android/app/build.gradle.kts) から読み込む。Android Studio の実行前にも生成が必要。Rust または UniFFI を変更したら再生成する。APK の出力先は `apps/android/app/build/outputs/apk/debug/`。

### 長文の入力と表示

Android の本文は EditText が保持する。入力通知では変更範囲をまとめ、64,000 UTF-16 コード単位を超える長文では入力が一段落してから変更部分だけを読み取る。変更前の本文と合わせる処理、Markdown の解析、装飾範囲の索引作成はバックグラウンドで行う。離れた位置を続けて編集すると、その間の範囲も読み取る。編集中の画面を離れる場合や手動保存時は未取得の原稿をその場で確保する。

長文では表示位置の前後約 1 画面を含む範囲だけに装飾を適用し、位置が一致する既存の装飾を再利用する。変換中の本文を再装飾せず、未確定入力は下書きとして扱う。保存待ちの間に追加入力があった場合は最新の原稿を取得するまで保存済みにしない。Rust への解析・保存要求は引き続き全文を使う。入力・スクロールの応答時間と IME・Undo・復帰動作は[実機での判定](clients.md)が必要。

### 検索結果のページ移動

検索語が 1〜2 文字でも、ノート名・別名・本文の一致をまとめて 50 件ずつ表示する。同じノートが複数の条件に一致しても 1 件として扱う。検索欄の下に現在の範囲（例「51–100 件」）を表示し、「前へ」「次へ」でページを移動できる。検索語を変えると実行中の検索を中断し、先頭ページから検索し直す。検索欄が空なら全ノートを一覧でスクロールできる。

検索結果から開いたノートで「戻る」を押すと、元のページとスクロール位置に戻る。ページ内の並びが変わった場合は画面の先頭にあったノートのパスを目印にする。確認時は 51 件以上に一致する短い検索語で 2 ページ目をスクロールし、候補を開いて戻った後に検索語と位置が保持されていることを確認する。

### 初回同期と送信待ちの確認

- 「同期先」で Sanukite Server、外部サービス、公式 Sync のいずれかに接続すると「同期する内容を確認」が開く。接続先、両側の件数と容量、送信・受信・統合のどれを行うか、同名のパスの件数と例（最大 10 件）を確認できる。公式 Sync の保存先は暗号化後の容量を表示し、件数と容量に削除記録を含む。
- 「同期を開始」で承認するまでファイルの送受信と変更監視を保留する。「後で確認」で閉じても承認待ちは残る。再起動した場合も「同期先 → 同期する内容を確認」から再開できる。確認後に端末のファイルが変わった場合は「内容を再取得」を選ぶ。同じパスに異なる内容がある場合は「競合を確認」で扱いを決める。
- 「同期先」で未送信数と競合数を確認する。「同期を待っているファイル」では追加・更新・削除・受信の種別、容量、保留理由を最大 50 件表示する。「一覧を更新」は端末内の状態を読み直す。
- 「接続を解除」では未送信数を確認する。解除後も端末と保存先のファイルは残る。公式 Sync の自動更新は購入元で別途停止する。契約満了後 30 日で本番データが削除されるため、必要なノートと添付は事前に端末で確認する。

### 外部フォルダ

- 「Vault 管理 → 外部フォルダを開く」は [Storage Access Framework](https://developer.android.com/training/data-storage/shared/documents-files) の URI 許可を保持する。アプリ内に作業用コピーを置き、開いたノート、保存後の版、復帰時のノートを原本と照合する。別の同期先を同時に使用できない。
- 既存ファイルは保存前の両側のハッシュと照合し、一時ファイルへの書き込み、読み戻し、原本の退避、置換、再検証を行う。双方に変更がある、権限がない、提供元が新規作成・改名に対応しない場合は作業用コピーを保持する。外部の原本を削除と推測しない。異常終了や提供元の障害で `.sanukite-*.old` や `.sanukite-*.new` が残った場合、元版と照合してから復旧する。この操作は提供元をまたいだ原子的な置換を保証しない。
- 「同期先 → フォルダ全体を照合」で Markdown と[共通コアが対応する添付](../crates/transport/src/lib.rs)（画像・PDF・音声・動画）の追加・更新を両方向に照合する。フォルダごとに一覧を取得し、前回確認した端末版と外部版のハッシュで変更を判定する。添付はバイナリのまま転送し、端末での保存には共通コアの版照合を使う。オフライン中に編集したノートや送信できなかった添付もここから再送できる。照合を中断しても、すでに確認済みの変更は残る。
- エディタからの添付挿入は 1 件 20 MiB、フォルダ照合は 1 ファイル 50 MiB まで。初回取り込み時にコピーした上限超過ファイルも、その後の照合では更新せず「要確認」に残す。Android 側は最大 64 KiB ずつ読み書きする。取り込みには端末の一時ファイル、保存用の空き容量と共通コアでの処理用メモリが必要になる。
- 権限切れの場合は「同じフォルダを選び直して再接続」を使う。保存先とフォルダの識別子が一致する場合だけ元の作業用コピーと照合する。両側の変更が重なる場合は「要確認 → 両方を保持」を選ぶと端末版を同じフォルダに同じ拡張子の別名で保存し、元の名前で外部版を取り込む。元の添付リンクは外部版を参照する。別名のコピーを外部にも送りたい場合はもう一度全体を照合する。
- 外部の改名・削除は自動反映しない。読み込み中の提供元や不完全な一覧から削除を推測せず、見つからない原本は端末の版を保持する。新しい名前の Markdown や添付は別のファイルとして扱う。端末のみに切り替えるには「同期先 → 端末のコピーを残して接続解除」を使う。
- 「フォルダを取り込む」は元のフォルダを書き換えない。「Vault を書き出す」は選択先に新しいフォルダを作る。ドットで始まる項目は対象外。QR は Google のスキャナーを利用できる場合に使える。招待文字列でも接続可能。

### Android の部品が読み上げソフトに渡す名前

[端末上の試験](../apps/android/app/src/androidTest/java/app/sanukite/NamesTest.kt)は、TalkBack などの読み上げソフトが受け取る情報（`AccessibilityNodeInfo`）を読み、操作できる部品のすべてに文字を含む名前があることを確かめる。開くのは、編集画面、検索、見出しとリンク、コマンド、Vault 管理、同期先、変更の確認、提案、版の履歴、HTML アプリの一覧、ページの表示とソースである。Compose は画面の外にはみ出した部品の文字を渡さないので、試験は、読み上げソフトと同じく部品を画面内に移してから読む。

本文とソースの編集欄には、`contentDescription` で名前を付けていた。Google の[検査規則](https://github.com/google/Accessibility-Test-Framework-for-Android/blob/master/src/main/java/com/google/android/apps/common/testing/accessibility/framework/checks/EditableContentDescCheck.java)は、編集できる欄にこれが付いていると誤りとして扱う。[Google の説明](https://support.google.com/accessibility/android/answer/6378120)によると、入力した内容の読み上げや移動の妨げになることがある。今は名前をヒントとして渡し、内容はそのまま読める。試験は、編集欄に `contentDescription` が付いていれば失敗する。

確かめたのは API 36 のエミュレータで部品が渡す情報だけで、TalkBack での実際の読み上げ、読む順序、実機での動作は確かめていない。公式同期の契約後の画面は、契約のあるアカウントが要るので調べていない。

## iPhone ・ iPad ・ macOS

[Apple プロジェクト](../apps/apple/) は iOS／iPadOS 17 以降と macOS 14 以降を対象とする。Xcode、XcodeGen、Rust、libclang のある Mac で、リポジトリのルートから実行する。iPhone・iPad の実機では Xcode で自分の開発チームを選択する。

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios \
  aarch64-apple-darwin x86_64-apple-darwin
bash apps/apple/build-native.sh
cd apps/apple
xcodebuild -project Sanukite.xcodeproj -scheme Sanukite-Mac -configuration Debug build
xcodebuild -project Sanukite.xcodeproj -scheme Sanukite-iOS \
  -destination 'generic/platform=iOS Simulator' -configuration Debug build
```

Xcode で `Sanukite-iOS` を選んでテストを実行する。実機、シミュレータ、Mac 向けの静的ライブラリと共通 Swift バインディングを再生成するにはビルドスクリプトを再実行する。配布用の署名、アイコン、プライバシー申告、公証・ストア提出は別途必要。

- [フォルダ選択](https://developer.apple.com/documentation/uikit/providing-access-to-directories)にはシステムの選択画面、セキュリティスコープ付き URL、ブックマーク、NSFileCoordinator を使用。Files の iCloud Drive 等では選択先を直接開く。外部と同期中のフォルダは Sanukite 経由の二重同期を禁止する。
- 長文では TextKit が通知する編集範囲をまとめ、24,576 UTF-16 コード単位を超える場合は通常 260 ms の入力休止後に変更部分を取得する。本文の再構成と解析はバックグラウンドで行う。手動保存時は最新の本文を編集欄から取得する。変換中や大きな貼り付けでは全文を取得する場合がある。古い解析結果を破棄し、以前の版の保存完了で新しい入力を保存済みにはしない。
- 「ノートを開く」では検索結果を 50 件ずつ表示する。実機では 1～2 字で検索し、一覧下部の「前へ」「次へ」で件数範囲が変わることを確認する。2 ページ目の候補からノートを開いて戻り、検索語・ページ・選択した候補の位置を確認する。検索語を変更すると先頭ページから再検索する。
- 前回のフォルダが開けない場合や、ブックマーク解決から前回のノートの読み込みまでに 1.1 秒を超えた場合は、端末用の一時メモを開いて起動処理を終える。一時メモは外部の Vault と独立し、Sanukite の同期対象に含めない。StoreKit と公式同期の準備は編集画面の準備後とアプリ再開時に実行する。
- 手動のフォルダ選択・再接続では最大 8 秒待ち、応答がなければ現在のメモを維持して再試行できるようにする。OS 内の処理は継続する場合があるが、遅れて届いた内容で新規メモや選択済みの Vault を差し替えない。これらの待ち時間は実機で測った起動速度ではない。`BridgeTests` には応答しない保存先を模擬した起動と再接続のテストを含めた。実機では Files がオフラインの状態で起動し、入力・アプリ再開・オンライン復帰後の再接続を確認する。
- 編集中に外部の原本が変更されて保存できない場合や接続が切れた場合は「端末に退避」または「ノートの操作 → 編集内容を端末の一時メモに保存」を使う。退避は利用者の操作で行う。処理中の外部保存は後から完了する場合がある。復帰後に「Vault 管理 → 前回のフォルダに再接続」で原本と比較する。再認可が必要な場合は元のフォルダを選び直す。退避したノートは「端末の一時メモを開く」で再表示できる。
- Server・外部サービス・公式 Sync への初回接続では「同期する内容を確認」で保存先、両側の件数と容量、同名ファイルを確認する。公式 Sync の保存先は暗号化後の容量を表示し、削除記録も含む。「あとで確認」で閉じて再起動し、承認前にノートや添付が送受信されず、変更の監視も始まらないことを確認する。同期画面を開き直し「同期を開始」を押すと転送が始まる。同名で内容が異なるファイルは競合として保留する。
- 「同期の状況」では送信待ち、競合と保留理由、対象ファイルの操作と容量を先頭 50 件まで表示する。別の Vault に切り替えた際に前の一覧や確認結果が残らないことも確認する。接続解除の前に送信待ち件数を確認する。公式 Sync の自動更新は別途停止が必要。満了後 30 日で本番データが削除される。
- スマホでは同梱 JavaScript コマンドだけを実行する。macOS 直接配布版では外部 JavaScript の導入、権限確認、提案の承認・却下に対応する。ビルド時に分離用の `sanukite-plugin` をアプリに同梱する。macOS の隔離機構で実際に許可と拒否が機能するか検証してから配布する。
- Mac の AI パネルからローカルの Codex、Claude Code、Gemini CLI を選ぶ。各 CLI の導入・認証とアプリからの実行可能性が必要。利用者が Vault 内での利用を許可して送信したときだけ実行する。スマホにシェルや任意 CLI は含めない。
- Mac の「ノートの操作 → 提案と承認履歴」で、提案元別にノートを選ぶ。差分、変更前、提案、現在の版を比較し、チェックした項目だけを一括承認・却下する。承認履歴には作成が新しい順に最大 50 件を表示する。承認後に編集したノートは上書きせず「変更前を別名で保存」で取り出せる。処理結果はノートごとに表示し、失敗した項目は選択したまま残す。

## 外部サービスの登録

Android は `apps/android/app/src/main/assets/`、Apple は `apps/apple/Shared/` に配布対象の設定ファイルを置く。Apple は追加後に XcodeGen で再生成する。環境間で OAuth クライアント ID が異なる場合は配布対象ごとに構成する。設定ファイルはアプリから読めるため機密値を入れない。

### 無料の外部同期

`providers.json` に有効なサービスだけを設定する。次は形式例。未設定の場合は UI に代替手段を表示する。

```json
{
  "dropbox": {"client_id": "DROPBOX_APP_KEY"},
  "github": {"client_id": "GITHUB_APP_CLIENT_ID"},
  "onedrive": {"client_id": "MICROSOFT_CLIENT_ID"},
  "google": {"client_id": "GOOGLE_CLIENT_ID"},
  "box": {"client_id": "BOX_CLIENT_ID", "broker": "https://broker.example.org"}
}
```

GitHub はデバイスコードと非公開リポジトリを使用。ほかの認可は OS のブラウザ／認証画面を使用し、現行の戻り先は `app.sanukite.oauth://callback`。このスキームを認めない提供元では、登録済みの戻り先に合わせてアプリの URI 受け付けと認可要求の両方を修正し、提供元の審査と実接続を経て有効化する。Box のトークン交換は運営者が管理する HTTPS ブローカーが必要。クライアントシークレットはアプリに同梱しない。

### 公式同期

`official.json` がない場合は提供停止。次は形式例。例示の URL には接続しない。ID は各ストアと検証サーバーに登録した値に合わせる。

```json
{
  "endpoint": "https://sync.example.org",
  "seller": "販売事業者名",
  "monthly": "sync_month",
  "annual": "sync_year",
  "oidc": {
    "authorize_url": "https://identity.example.org/authorize",
    "device_url": "https://identity.example.org/device/code",
    "verification_origin": "https://identity.example.org",
    "audience": "https://sync.example.org",
    "token_url": "https://identity.example.org/token",
    "client_id": "PUBLIC_CLIENT_ID",
    "scope": "openid offline_access"
  }
}
```

公開クライアントの PKCE に対応し、公式サーバーが検証できる audience のアクセストークンを発行する OIDC 設定が必要。ログイン後に契約を照会し、Apple は appAccountToken、Play は obfuscatedAccountId にアカウント UUID を使用する。購入情報はサーバー側で検証する。macOS の直接配布版には実際の税込請求額を示す `webMonthlyDisplay` と `webAnnualDisplay` を両方設定した場合だけ Stripe の購入画面への導線が現れる。復旧キーは利用者が別途安全に保管する。資格情報は Android Keystore で保護するか Apple Keychain に保管する。アカウント削除は確認後に実行する。ストアの解約は別の操作となる。

モバイルの公式同期の新規契約では、ストアの購入画面を開く直前に契約状態を再照会し、`officialPreflight` で購入枠を予約する。アカウント UUID とストアの一致、有効期限が未来であることを確認する。満員、販売停止、通信失敗、予約情報の不一致では購入画面を開かない。既存契約の照会、購入済み取引の検証・復元、広告削除の買い切りは購入枠を必要としない。

### 広告削除

- iOS は StoreKit 2 の非消費型商品 `app.sanukite.removeads`。購入と復元の結果を端末で検証し、購入の更新を監視する。
- Android は [Google Play Billing](https://developer.android.com/google/play/billing/integrate) の非消費型商品 `sanukite_remove_ads`。Gradle の `sanukiteBillingVerifier` に HTTPS の検証先（公式サーバーの `/play/verify`）を設定した場合に限り販売する。購入トークンの検証後に権利を反映し、承認する。
- スポンサーは事前審査済みの静的テキストだけを「Vault 管理」の末尾に表示する。Android の Gradle プロパティ `sanukiteSponsor` と `sanukiteSponsorReport`、iOS の Info.plist の `Sponsor` と `SponsorReport` に表示文・報告先メールを指定する。既定では空欄で広告通信はない。

## 検証状況

Windows 上でホスト用 Rust ライブラリから両言語の UniFFI コードを生成し、Android 本体の Kotlin を JDK 21、Kotlin／Compose コンパイラ 2.2.21、Android 15 の Robolectric API クラス、実際の依存ライブラリと生成済み UniFFI コードでコンパイルした。単独コンパイルでは Gradle 生成の BuildConfig と同じフィールドを空値で与えた。UTF-8 と UTF-16 変換 3 件、絵文字の後にあるタスクと変更済みのチェック欄の判定 1 件、外部フォルダでの両側の変更・原本欠落・改行差の扱い 2 件、添付の形式・バイナリ往復・読み取り異常時の保持 3 件、検索のページ移動と位置復元 2 件、初回同期と待機中の表示 3 件、長文の部分取得・版の競合・取り消し相当の変更・表示範囲の抽出 4 件の計 18 件の JUnit が成功。さらに、実機試験コード 4 件のテストランナーと保存先の Context をホスト用に差し替え、Kotlin → JNA → Windows 用 Rust DLL 経由で、日本語と絵文字の保存・読込、解析、同梱 JS 提案・承認・取り消し、添付の作成・上書き・古い版の拒否、短い検索語でのページ移動、選択範囲のタスク表示と本文・提案の不変を確認した。実機の SAF プロバイダーは使用していない。

[認証機能追加時の CI](https://github.com/hckaye/sanukite/actions/runs/50649783435) では Android SDK 36・NDK 28.2 で arm64 と x86_64 のライブラリを生成し、単体試験とデバッグ APK 2 種の作成に成功した。[Android 35 x86_64 エミュレータで Linux との往復同期を含む 8 件](https://github.com/hckaye/sanukite/actions/runs/50699572458) に合格した。Xcode で iOS と macOS をビルドし、iPhone シミュレータの XCTest 9 件に合格した。その後、[macOS との双方向同期を含む 10 件](https://github.com/hckaye/sanukite/actions/runs/50695973707/job/156433827871) に合格した。HTML アプリ、リンクの候補、添付の表示を加えた後は、[Apple の CI](https://github.com/hckaye/sanukite/actions/runs/50931605515) が両方のアプリをビルドして iPhone 17 Pro のシミュレータで 17 件に合格し、[Android の CI](https://github.com/hckaye/sanukite/actions/runs/50931605395) が Android 35 のエミュレータで 12 件に合格した。端末上の試験はその後 17 件に増やし、手元の API 36 のエミュレータで通った。その後の [Apple の CI](https://github.com/hckaye/sanukite/actions/runs/50962790411) は、iPhone 17 Pro で 18 件、iPad Pro 13 インチ (M5) で 17 件に合格し、ビルドした macOS 版の起動、ノートへのキー入力、保存を確かめた。実機、配布署名、外部認可、課金復元、広告表示、公式同期の実サービス接続は未確認。[公開条件](clients.md) の性能測定、IME・外部競合の試験、利用者比較、アクセシビリティ、審査と採算判定は未達成。
