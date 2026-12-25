# Sanukite の保存と同期

[実装計画](../PLAN.md) ｜ [公式同期の料金・インフラ・採算](official-sync.md) · 設計案。表の対応は開発目標で、動作確認済みを意味しない。

## 1. 保存場所と同期先を分ける

**端末にどう保存するか** と **別の端末へどう届けるか** を Vault ごとに決める。例えば iPhone と Android ではアプリ内、Windows と Linux では任意のローカルフォルダに置き、同じ Sanukite Server に接続して使えるようにする。

| 作り方 | ローカルの実体 | 同期を担当するもの |
| --- | --- | --- |
| 端末だけで使う | アプリ内またはユーザーが選んだフォルダ | なし。後から接続可能 |
| サービスに接続する | オフラインで読み書きできるローカルコピー。モバイルはアプリ内を既定とする | Sanukite が選択先の公式 API を使用 |
| 同期済みフォルダを開く | iCloud Drive などで OS が提供するフォルダ | OS／ファイル提供元。Sanukite 側の送受信は停止 |

同一の Vault に同時に接続する同期先は 1 つ。複数の Vault は別々のサービスを選べる。外部フォルダでは、OS 同期の有無を自動判定できなければユーザーに確認する。外部プロバイダーがフォルダ操作や確実な書き込みを提供しない場合は、理由を示してローカルへのコピーを提案する。未取得のファイルがある外部フォルダのオフライン利用は保証しない。

### 保存先の扱い

- **PC** は選択フォルダを直接開く。通常のファイル変更通知に加えて、起動・復帰時に再走査する。アクセス範囲外を指すリンク、危険な相対パス、大小文字や Unicode 正規化によるファイル名の衝突は書き込み前に検出する。
- **iOS／iPadOS** は [UIDocumentPicker のフォルダ選択](https://developer.apple.com/documentation/uikit/providing-access-to-directories) と security-scoped URL、ブックマーク、NSFileCoordinator を使う。Files から選べる範囲と権限に従う。
- **Android** は [Storage Access Framework](https://developer.android.com/training/data-storage/shared/documents-files) の `ACTION_OPEN_DOCUMENT_TREE` と永続 URI 権限を使う。`content://` を通常のパスに変換せず、対応操作を問い合わせる。Android 11 以降のルート等の選択制限を尊重する。
- **共通** で作成、更新、改名、削除の可否を確認する。権限失効、未マウント、列挙失敗、プレースホルダーは「未確認」として同期を止め、再接続を案内する。空フォルダや全件削除と解釈しない。

## 2. サービス別の接続方針

**Windows・iPhone・Android・Linux の 4 環境で開発を始める。** P0 でフォルダ選択・権限失効・外部変更を試作し、P1 でローカル保存と復旧を実装する。P2 で 4 環境を Sanukite Server に接続し、P3 の MVP ではどの環境でも「同期なし」「Sanukite Server」「Dropbox」を選べるようにする。

表は先行 4 環境での予定。P5 で macOS への対応と iPad 向け最適化を進め、各接続先で認可・保存・復帰を確認する。P6 で移行と復元を検証し、実際に利用できる OS と接続先の組み合わせを公開する。個人・組織アカウントで使える権限や提供地域はサービスごとに確認する。

| 接続先 | 目標と時期 | 接続方法と公開の条件 |
| --- | --- | --- |
| Sanukite Server | P2・4 環境から接続 | [起動時に QR、PIN、OIDC から登録方式を選択](server-run.md#登録方法を選ぶ)。公式アカウント不要。 |
| Sanukite Sync | P4・4 環境から接続 | [公式運営の月払い・年払い](official-sync.md)。[ブラウザまたは QR でログイン](official-sync-run.md#公式アカウントとqrログイン)し、既存の契約を復元できる。 |
| Dropbox | P3・4 環境 | [App Folder と PKCE](https://developers.dropbox.com/oauth-guide) を使用。[変更カーソルと rev](https://developers.dropbox.com/dbx-file-access-guide) で差分・版を管理。[本番承認](https://docs.dropboxapi.com/dropbox-api/docs/developer-resources/developer-guide) を一般公開前に取得。 |
| iCloud Drive | P3・Windows と iPhone。P5・macOS と iPad | [公式クライアント](https://support.apple.com/en-us/118443) が提供するフォルダを開く。Windows は iCloud for Windows、iPhone は「ファイル」経由。Apple Account のパスワードを預からない。 |
| GitHub | P4・4 環境 | GitHub App を選択した非公開リポジトリに限定。[Device Flow](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-a-user-access-token-for-a-github-app) と Contents 読み書き権限を基本にする。変更をまとめ、[expectedHeadOid](https://docs.github.com/en/graphql/reference/commits) を指定してコミット。履歴に残る本文、公開設定、添付サイズ、ブランチ保護を事前に表示。 |
| OneDrive | P4・4 環境 | Microsoft Graph の [アプリフォルダ](https://learn.microsoft.com/en-us/graph/onedrive-sharepoint-appfolder) と委任権限 `Files.ReadWrite.AppFolder` を使用。[権限表のプレビュー表記](https://learn.microsoft.com/en-us/graph/permissions-reference#filesreadwriteappfolder) を踏まえ、個人・組織別に同意、変更取得、版を指定した更新を検証。 |
| Google Drive | P4・4 環境 | [drive.file](https://developers.google.com/workspace/drive/api/guides/api-specific-auth) でアプリが作成した通常の Markdown とユーザーが許可したファイルを双方向編集。フォルダ選択で既存全階層に権限が及ぶと仮定しない。[用途制限](https://developers.google.com/workspace/workspace-api-user-data-developer-policy) に従い、アプリ全体のバックアップには使わない。 |
| Box | P4・4 環境 | ユーザーが対象フォルダを指定。[認可コードの交換](https://developer.box.com/reference/post-oauth2-token) に必要な秘密情報は公開クライアントに含めず、公式運用または自前で起動できる OSS の認可中継を用意する。[管理者承認](https://developer.box.com/guides/security) と API 契約枠を確認。 |
| iCloud の Sanukite 専用領域 | P0 調査／P4 判定 | [CloudKit](https://developer.apple.com/documentation/cloudkit) の専用コンテナを候補にする。Apple 端末での利用と、他 OS からの利用可否を別々に判定する。 |

**iCloud の判断**　[CloudKit Web Services の案内](https://developer.apple.com/documentation/cloudkit/obtaining-an-api-token-for-an-icloud-container) は他プラットフォームからのアクセスに言及している。一方、[Apple の開発者契約](https://developer.apple.com/support/terms/apple-developer-program-license-agreement/) では Application、Web Software の定義や iCloud の追加条件がある。対象クライアントの利用資格、認証、失効、データ移行を確認してから提供する。CloudKit を使えても Android／Linux で任意の iCloud Drive フォルダを開けるわけではない。この組み合わせではまず Server など共通の接続先を案内する。

### ユーザーが接続するとき

1. **選ぶ**　「同期」を開くと、利用可能なサービス、保存先の範囲、別途必要な契約を表示する。既存 Vault の認識にはアカウント・保存先 ID を使い、同名の別フォルダを区別する。
2. **認可する**　[ネイティブアプリ向け OAuth](https://www.rfc-editor.org/rfc/rfc8252) と [現行の推奨事項](https://www.rfc-editor.org/rfc/rfc9700.html) に沿い、システムブラウザ、PKCE、OS ごとの正規のコールバックを基本にする。例外は提供元の公式フローに従う。認可中継が必要な場合は運営者と通過する認証情報を説明する。本文は端末と接続先で直接送受信する。
3. **確認する**　新規作成・既存を開く・両側を統合する選択肢と、件数、容量、衝突、送信先を表示する。両側にデータがある初回は削除を推定しない。同期開始後も「端末に保存済み」「送信待ち」「同期済み」「要確認」を区別する。

現行アプリの自前 Server、各社 API、公式 Sync の新規接続では、先に認証・端末登録を行い、ファイル情報だけを照会する。端末と同期先のどちらにデータがあるかで開始操作を決め、同名ファイルを最大 10 件例示する。同名でも内容が同じとは限らない。公式 Sync は暗号化後の容量と削除記録を含む。確認を保留すると、再起動後も本文と添付を送受信しない。確認中に端末のファイル一覧や更新情報が変わったら再確認する。転送時には同期先の変更と競合を別途照合する。OS 同期フォルダーと、確認を指定しない従来の CLI 接続は対象外。

送信待ちと競合の内訳は、最初の 50 件を確認できる。接続先の変更前に競合を解決し、未送信の変更を確認する。解除時は旧接続先の削除待ちを破棄し、端末内のファイルを残す。接続先の端末登録や認可の取り消し、サービス上の原本の削除はそれぞれ独立した操作となる。公式 Sync からの切替時は [自動更新の停止と保管期限](distribution.md) を案内する。接続解除だけでは契約は終了しない。

### 公式 Sync と自前 Server の境界

公式アカウントは Sanukite Sync を選んだときだけ必要。両者で差分の形式、変更 ID、競合解決、履歴からの復元を共用する。自前 Server は公式の認証・決済・ストレージに接続せず単独で動作し、公式プランの容量・Vault 数・契約照会を持ち込まない。

公式 Sync の使用量は設定から確認できる。80% 到達で整理方法を示し、上限時は増加分の送信だけを保留する。受信、書き出し、履歴の整理、切替、ローカル保存は継続する。未送信分は容量が空き次第、基準版を照合して再開する。自動の有料増量や現行ファイルの削除はしない。

運営側の[クラウド利用枠](official-sync.md)が原因で同期できない場合は「サービス側で同期を保留中」と表示し、利用者に容量の整理を促さない。ローカル保存と未送信キューを維持し、復旧後に自動再開する。初期構成では運営者の自宅サーバーが停止していても同期できる。

## 3. 同期でノートを失わないための設計

### 同期に含めるもの

Sanukite が送受信するのは、Vault に保存された Markdown と指定の添付、およびそれらの改名・削除だけとする。索引 DB、下書き、端末設定、認証情報、ターミナルの履歴、`.git`、`.obsidian` は対象外とする。

[Vault 内の HTML アプリ](vault-apps.md) のコード（HTML・CSS・JavaScript・JSON）は添付許可リストに含めず、Sanukite の同期では送受信しない。コードの同期を導入するときは利用者が明示的に選んだ一式を対象にする。実行許可とノートへのアクセス許可は端末内に保存し、同期しない。OS のフォルダー同期でコードが届いた場合も、その端末で内容を確認して許可するまで実行しない。

- [プラグイン](plugins.md) のソース、インストール状態、権限、[AI やプラグインが提案した差分](clients.md) は端末内の Vault 外に置く。OS 同期フォルダにも書き出さない。同期先から取得したファイルでプラグインを起動したり権限を与えたりしない。
- Sanukite 経由の提案は、ユーザーが承認し、基準版の一致を確認して保存に成功した内容だけを送信する。提案中・却下済みの差分や保存に失敗した変更は送信待ちに入れない。
- 外部エディタや CLI が直接書き込んだファイルには Sanukite の承認手順が介在しない。保存済みの外部変更として取り込み、同じノートに編集中の内容や未処理の受信版があれば、次の送信前に照合する。

### 保存と送受信

1. ローカル保存を最優先する。Rust コアの Vault が対象ファイルごとに保存、外部変更の取り込み、同期の受信反映を順に処理し、書き込み直前に実ファイルと基準版を照合する。通常のファイルは同じディレクトリの一時ファイルから置換する。置換が使えない保存先は退避と書き込み後の確認を行う。失敗時は下書きを残し、完了表示を出さない。
2. 端末側の永続記録に、変更 ID、対象、共通の基準版、内容ハッシュ、未送信操作を保持する。保存と DB 更新の間に終了しても、保存前に残した記録と実ファイルを照合して再開する。置換の前に終了して残った一時ファイルは、この記録から名前が分かるので、次に Vault を開いたときに消す。索引の再作成で未送信操作を消さない。
3. 接続先から変更と削除を取得する。受信データを確実に記録してから取得位置を進める。カーソル失効時は全件照合する。
4. 変更予定と取得した版を突き合わせる。更新先の版が変わっていれば再取得する。条件付き更新が保証されない API では、同時更新を再現して版を回収できるか検証する。保証が取れない場合は別ファイルに保存してユーザーに統合を求める。事前に版を読むだけで無条件に上書きしない。
5. タイムアウト時は変更 ID またはリモートの内容を確認して再送する。認可失効なら再認可、容量超過なら送信保留、利用制限なら指定待ち時間に従う。いずれもローカル編集は続けられる。

### 競合の見え方

| 状況 | 挙動 |
| --- | --- |
| PC で上段、スマホで下段を編集 | 共通の基準版を含めた 3 方向比較を行い、独立した変更だけを自動統合する。 |
| 同じ行を変更、基準版が不明、同じ添付を別々に更新 | 両版を残す。差分画面で片方を採用、両方を保持、手動統合から選べる。 |
| 一方で削除、他方で編集 | 編集内容を復旧可能に保ち、削除の確定を保留する。削除記録の保持期間を超えた端末は再照合する。 |
| 未保存のノートに同期受信・外部編集が重なる | 受信版と外部編集版を別々に退避し、手元の編集と各版を照合するまでそのノートの反映と送信を保留する。日本語 IME の変換中は文字列・選択範囲に触れず、確定または取消後に照合する。 |
| 差分の確認中に同期・外部編集・手入力で対象が変わる | 古い差分の適用を止める。未処理の変更を照合し、最新の内容に対する差分を改めて確認する。 |

この設計は個人の非同期編集が対象。共同編集用 CRDT は導入しない。OS 同期フォルダでは提供元が送信対象と競合処理を決める。Sanukite は端末上で検出できた版違いを保護する。既存の設定ファイルなども提供元が同期し得ることをフォルダ選択時に示す。

## 4. Sanukite Server を 1 コマンドで起動する

**同じ LAN なら、実行ファイルを 1 個ダウンロードし、設定ファイルを書かずに招待 QR を表示できる** ことを P2 の目標にする。Windows・Linux・macOS の OS 別、CPU 別（x86_64／Arm64）に配布する。Rust の実行ファイルに [SQLite](https://github.com/rusqlite/rusqlite)、[rustls](https://rustls.dev/docs/rustls/)、[QR 生成](https://github.com/kennytm/qrcode-rust) を組み込み、Docker、外部 DB、追加のランタイムは不要にする。[単体版の作成方法と起動オプション](server-run.md)を参照。

### 最初のノートを同期する

1. **起動する**　ダウンロード先で Windows は `.\sanukite-server.exe`、Linux・macOS は `./sanukite-server` を実行する。保存先と証明書を自動作成し、LAN 内の HTTPS 接続先、保存場所、最初の招待をターミナルに表示する。接続に使えるネットワークが複数あれば選択を求める。
2. **最初の端末をつなぐ**　アプリの「同期 → Sanukite Server」で QR を読み取るか、招待文字列を貼り付ける。QR を読み取れるのは iOS、Android と、カメラのある Linux と Windows の PC である。macOS は貼り付けだけである。接続先と対象 Vault を確認し、端末内のノートを送る。
3. **別の端末で開く**　同じ OS ユーザーが別のターミナルで起動コマンドに `pair` を付けて実行する（例 `./sanukite-server pair`）。対象 Vault の新しい招待を別の端末で読み取り、最初のノートを開く。期限切れの招待も同じ操作で再発行できる。

### 接続できる範囲

- **既定は LAN 内**　選んだプライベートアドレスで待ち受け、同一サブネットからの接続に限定する。ルーターのポート開放は行わない。端末間の通信が遮断されている場合は、ファイアウォールや [iOS](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy)・[Android](https://developer.android.com/privacy-and-security/local-network-permission) のローカルネットワーク権限を確認する手順を示す。
- **LAN での初回接続**　管理者の画面から直接取得する招待に HTTPS の接続先、サーバー専用のルート証明書の指紋、短時間だけ有効な単回トークンを含める。アプリは指紋を照合し、[この接続専用の信頼設定](https://docs.rs/rustls/latest/rustls/struct.RootCertStore.html) で証明書の期限と[接続先の一致](https://www.rfc-editor.org/rfc/rfc9525.html)を検証してからトークンを送る。端末ごとに失効可能な資格情報と交換し、招待・資格情報はログに記録しない。
- **インターネット公開は明示設定**　管理者が通信経路、公開用ホスト名、信頼された TLS 証明書と更新手段を用意する。Server に証明書と秘密鍵を指定する。代わりに同一ホストの [Caddy などで HTTPS を終端](https://caddyserver.com/docs/automatic-https) する場合は、背後の Server をループバックだけで待ち受けさせる。公開時も端末認証を必須とする。

### 再起動と復元

- **再起動**　通常は前景で動き、同じ OS ユーザーが同じコマンドを実行すると、実行ファイルと別のユーザーデータ領域から設定、鍵、端末登録、ノートを再利用する。新しい招待は自動発行しない。
- **保存**　本文と添付を永続化した後、SQLite で基準版を照合し、版、変更順序、削除記録を確定する。同じ変更 ID の再送には同じ結果を返す。
- **復元**　初版は停止中に [SQLite の関連ファイル](https://www.sqlite.org/howtocorrupt.html) と本文・添付・鍵を含むデータディレクトリ全体を保護された別の場所へ退避する。復元時は同じ時点の一式を戻し、失効済みの権限が復活しないよう端末を再登録して変更を照合する。

### エディタの起動と同期速度

- **エディタは Server の起動や応答を待たない。** 保存済みのノートは端末から開き、接続と再送は入力可能になってから非同期で進める。サーバー停止中もローカル編集と保存を続け、未送信分を保持する。
- WebSocket で更新を知らせ、HTTPS で未受信分を取る。両端が前景、安定した同一 LAN、10 KiB のノート 1 件で保存から相手の画面反映まで p95 で 2 秒以内を仮目標とする。第三者 API の反映時間とは別に計測する。
- [iOS のバックグラウンド処理](https://developer.apple.com/documentation/backgroundtasks/choosing-background-strategies-for-your-app) と [Android WorkManager](https://developer.android.com/develop/background-work/background-tasks/persistent/getting-started/define-work) は OS の実行機会を使う。前景復帰、保存、手動更新で必ず未処理を確認し、休止中の常時接続を前提としない。

**データの見え方**　P2 の自前 Server は HTTPS で転送し、管理者が保存内容を読める可能性がある。P4 の [公式 Sync](official-sync.md) では端末側のエンドツーエンド暗号化を提供開始条件とする。接続先ごとの保護範囲と、同期は誤削除も伝えることを接続前に示す。

## 5. 接続先ごとの合格条件

実際の提供元に対し、新規と既存の接続、2 端末の同時更新、削除と編集の衝突、アップロード直後の切断、認可失効からの再開を確認する。**消失・二重反映がなく、未解決の版はユーザーが回収できる** ことを公開条件にする。OS 固有の認可と復帰は対象 OS ごとに確認する。公開できない組み合わせは、理由と使える代替先をサービス選択画面に表示する。

共通コアでは、同じノートへの IME 入力中に外部編集と同期受信が重なっても各版を回収できることを確認する。P3 では単一ノートの提案、P4 では一括提案について、承認前後と却下時の送信内容を比較し、承認・保存した本文だけが他の端末に届くことを確かめる。
