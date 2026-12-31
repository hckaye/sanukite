# 外部同期先の接続

[同期仕様](sync.md) · [実装](../crates/providers/src/lib.rs)

`sanukite-providers` はネットワークを使う同期 Rust API。ワーカースレッドから呼び出す。実サービスでの審査・接続・競合復旧は未検証。各サービスで開発者アプリを登録し、実際の認可方式、アクセス範囲、利用制限を確認してから提供する。

| provider | 登録と root | 接続と更新の扱い |
| --- | --- | --- |
| dropbox | [App Folder](https://developers.dropbox.com/oauth-guide) 権限。root は直下の Vault フォルダ名 | PKCE S256、オフライン認可。[変更カーソルと rev](https://developers.dropbox.com/dbx-file-access-guide)、追加時 strict_conflict、削除時 [parent_rev](https://docs.dropboxapi.com/dropbox-api/api-reference/user-endpoints/files/delete-v-2) を使用。 |
| github | [GitHub App の Device Flow](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-a-user-access-token-for-a-github-app) と Contents 読み書き。root は owner/repo。ユーザーが選んだ初期コミットのある非公開リポジトリに限定する | 既定ブランチを読み、公開リポジトリや切り詰められたツリーを拒否する。[expectedHeadOid](https://docs.github.com/en/graphql/reference/commits) で更新。複数ファイルをまとめるには github_commit を使用。削除しても履歴に本文が残る。 |
| onedrive | root は [Files.ReadWrite.AppFolder](https://learn.microsoft.com/en-us/graph/onedrive-sharepoint-appfolder) 直下の Vault 名。Microsoft Entra でネイティブアプリを登録する | PKCE、eTag、[条件付きアップロードセッション](https://learn.microsoft.com/en-us/graph/api/driveitem-createuploadsession)。同名競合は失敗として扱う。既存の空ファイルへの切替は手動確認が必要。 |
| google | [drive.file](https://developers.google.com/workspace/drive/api/guides/api-specific-auth) と PKCE。root はアプリが作ったフォルダ、またはユーザーが許可したフォルダの ID | 作成、一覧、版の前後照合付き取得に対応。フォルダを選んでも権限外のファイルは見えない。既存ファイルの更新と削除は[下の手順](#google-drive-の更新と削除)で行う。権限がないファイルは Error::Manual を返し、両版を残す。 |
| box | root は許可対象フォルダの数値 ID。broker は下記中継の HTTPS オリジン | [認可コード交換](https://developer.box.com/reference/post-oauth2-token)、マーカーで一覧取得。[版追加](https://developer.box.com/reference/post-files-id-content)・削除は If-Match を送る。 |

## Google Drive の更新と削除

Drive API v3 には、版を条件にした更新がない。[v2 のファイル](https://developers.google.com/drive/api/v2/reference/files)には ETag があり、古い ETag を `If-Match` に付けた書き込みは 412 で断られるという報告がある。ただし Google の文書に記載はない。実アカウントでも未確認のため、これだけには頼らず、次の順で確かめる。

1. ETag と最新のリビジョンを読み、その後で版が一覧のときと同じことを確かめる。違えば書き込まず、次の同期で取り込む。
2. v2 の[更新](https://developers.google.com/drive/v2/reference/files/update)に `If-Match` を付けて送る。412 なら書き込まない。
3. 更新の後で[リビジョンの一覧](https://developers.google.com/workspace/drive/api/guides/manage-revisions)を読む。元の版と今回の版の間に別の版があれば、その内容を「（ほかの端末版 …）」という名前の別ファイルとして保存し、全端末へ送る。

`If-Match` が効かない場合に残る隙間は、版の確認から更新の完了までである。その間に保存された版も、手順 3 で別ファイルに残す。手順 3 の途中で通信が切れると、別ファイルは作られない。その場合も、上書きされた版は Drive の「版を管理」に通常 30 日残る。

削除はゴミ箱への移動で行い、完全には消さない。30 日以内なら Drive で戻せる。移動の直前に保存された変更を見つけた場合は、ゴミ箱から戻して次の同期で選択を求める。

## Windows・Linux で登録情報をあらかじめ設定する

配布者は各社にアプリを登録し、クライアント ID と登録済み転送先を次の形式で用意する。認証トークン、クライアントシークレット、同期フォルダーやリポジトリ名を含めない。実行ファイルと同じディレクトリの `providers.json` または環境変数 `SANUKITE_PROVIDER_CONFIG` で指定した絶対パスから読み込む。環境変数を優先する。Vault 外で管理し、ノートや外部プラグインから参照先を指定させない。設定は接続を選んだときだけ読む。

```json
{
  "dropbox": { "client_id": "DROPBOX_APP_KEY", "redirect_uri": "http://127.0.0.1:47838/callback" },
  "github": { "client_id": "GITHUB_APP_CLIENT_ID" },
  "onedrive": { "client_id": "MICROSOFT_CLIENT_ID" },
  "google": { "client_id": "GOOGLE_CLIENT_ID" },
  "box": { "client_id": "BOX_CLIENT_ID", "broker": "https://broker.example.org" }
}
```

転送先の省略時は上記 Dropbox と同じ値を使う。GitHub のデバイスフローでは転送先を使わない。利用するサービスの行だけを残し、各社のアプリ登録に合わせて値を差し替える。モバイルと Mac の登録方法は [専用のビルド手順](mobile-build.md) を参照。

登録済みなら同期先と保存する場所を指定し、転送先や中継先を確認してブラウザーから認証する。Dropbox と OneDrive は Vault 名が保存先の初期値で、新規作成するときだけチェックを入れる。事前設定がない場合は手動入力もできる。開発版に実サービスの登録情報は同梱していない。

## 呼び出し手順

1. `begin` に次の形式で設定を渡す。redirect_uri は登録値に一致させる。GitHub は redirect_uri 不要。broker は Box に必須。Google で秘密鍵を要する登録方式でも利用できる。

```json
{
  "provider": "dropbox",
  "client_id": "registered-app-key",
  "redirect_uri": "http://127.0.0.1:47621/callback",
  "root": "Notes"
}
```

2. 返された url をシステムブラウザで開き、pending はアプリ内だけに保持する。認可後の完全なコールバック URL と照合して `complete(pending, callback)` を呼ぶ。GitHub では user_code を本人に表示して interval 秒以上待ち、空文字の callback で照会する。Error::Retry の指定秒数を守る。
3. 戻り値の認証情報は Vault 外の OS 保護領域に保存し、ログ、履歴、同期に含めない。`Client::connect` で開く。期限前、または認可失効時は `refresh` の結果を直ちに置換保存する。GitHub は再認可する。切断時には提供元のアプリ設定から権限も解除する。
4. Dropbox・OneDrive で新規作成を選んだときだけ `create_root` を使う。`snapshot` または前回確定した Snapshot を渡す `changes` で、保存先 ID と一覧を得る。Dropbox では継続カーソルを使い、他は全件照合する。走査失敗を空フォルダとみなさない。ID が変われば照合を止める。
5. 一覧の Entry を `read` と `write` の基準版に使う。新規作成の base と、削除の data だけを None にする。Error::Conflict、通信中断時には最新の一覧と本文を取り直し、ローカルの未送信分と照合する。Error::Manual なら別名を選ぶ。自動で無条件の上書きをしない。

## 公式同期のログイン

信頼するサービス運営者が固定した authorize_url、token_url、client_id、redirect_uri、scope を `oidc_begin` に渡す。認可とトークンの URL は HTTPS 専用。コールバックは登録済み URL と照合し、`oidc_complete` に pending とコールバック URL を渡す。token には API 用の署名済みアクセストークンを使う。利用する認証基盤は API に対応する audience を設定し、必要な場合は更新権限を scope に含める。空でない refresh だけを OS 保護領域に保存し、`oidc_refresh` 成功時に新しい値と交換する。Vault や招待から認証先設定を読み込まない。

## OAuth 中継を自分で運用する場合

`cargo build -p sanukite-providers --features broker --bin sanukite-oauth-broker --release` でビルドする。プロセスに SANUKITE_PROVIDER（box または google）、SANUKITE_CLIENT_ID、SANUKITE_CLIENT_SECRET、SANUKITE_REDIRECT_URI を渡す。1 インスタンスは登録済みの 1 アプリ、1 つの HTTPS コールバック専用。公開クライアントへ秘密情報を同梱しない。

127.0.0.1 の SANUKITE_PORT（既定 47174）に待ち受ける。信頼できる HTTPS プロキシから POST /token のみを転送する。要求の頻度と本文サイズを制限し、要求・応答の記録とキャッシュを無効にする。コードと更新トークンが中継を通ることを本人に明示し、検証済みのコールバックを使う。ノートの通信は中継しない。

`cargo test -p sanukite-providers --all-features` で HTTP 応答を差し替えた試験を実行できる。アクセストークン、アカウントや外部契約は不要。
