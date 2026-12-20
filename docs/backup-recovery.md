# 公式 Sync の暗号化バックアップを隔離して復元する

[運営設計](official-sync.md) · [復旧ツール](../services/sync/tools/restore.mjs)

対象は公式サービスの B2 バックアップ。自前の単体 Server には [Server 専用の手順](server-run.md) を使う。作業前に、対象アカウントの本人確認、削除要求と保管期限、復元の許可を確認する。障害時にも期限切れデータやアカウントの削除要求を取り消さない。

## 用意するもの

- Node.js 24.4 以降と、十分な空き容量のある暗号化された隔離先。同期フォルダや稼働中のサービスの保存先は避ける。OS の権限で作業担当者だけがアクセスできるようにする。
- 対象 Sync アカウントの UUID。ログイン ID や決済 ID は使わない。担当者はノートの復旧キーを収集しない。
- 読み取り専用の B2 アプリケーションキー。対象バケット 1 個に限定し listFiles と readFiles を許可する。必要に応じて listBuckets を追加できる。可能なら対象アカウント UUID とスラッシュをプレフィックスに指定する。運用中の書き込みキーを流用しない。
- バケット名 B2_BUCKET、バケット ID B2_BUCKET_ID と、復元専用の B2_RESTORE_KEY_ID、B2_RESTORE_KEY をプロセス環境に渡す。秘密情報を引数やログに残さない。

## 手順

1. services/sync ディレクトリで `node tools/restore.mjs ACCOUNT_UUID NEW_PRIVATE_DIRECTORY` を実行する。2 つの引数を実際の UUID と新しいディレクトリ名に置き換える。既存のディレクトリは上書きしない。ツールは [B2 Native API v4 の認証](https://www.backblaze.com/apidocs/b2-authorize-account)、[現行オブジェクト一覧](https://www.backblaze.com/apidocs/b2-list-file-names)、[名前による取得](https://www.backblaze.com/apidocs/b2-download-file-by-name)だけを行う。隠された旧版は取得しない。
2. STAGED.json が存在し、バイト数と版数が妥当かを確認する。暗号文と JSON 管理情報の組、取得時のファイル ID、長さ、SHA-256、Vault の鍵識別子、処理前後の一覧、SQLite の整合性を確認してからこのファイルを作る。失敗時に部分ファイルが残ることがある。隔離を保ち、欠落や更新途中の原因を確認して、新しいディレクトリで再試行する。
3. ledger.sqlite3 で Vault と履歴を照合する。現在版はファイルごとの最大連番から再計算する。暗号文は UUID のサブディレクトリに保存する。決済参照、アクセス権、ログイン情報は復元せず、契約を無効状態に保つ。
4. 本人の端末にある最新状態や削除記録と比較する。バックアップ作成が遅れている間の変更は含まれない。SHA-256 は転送・保管の破損検出に使う。実際の復号・認証は本人の端末と復旧キーで確認する。作業後の隔離データは保管方針に従って破棄する。

このツールは隔離先への取り出しまでを担当し、本番 R2・Durable Objects への書き戻し、利用者への自動配信、契約の再有効化は行わない。実際の 24 時間以内の復旧点と 4 時間以内の同期再開の達成は、実運用相当のリハーサルで別途測定する。

`node --test test/restore.test.js` は模擬 B2 によるページ分割、欠損、ハッシュ不一致と隔離先の保護を確認する。`node --test test/worker.test.js` は Miniflare のローカル Worker・SQLite Durable Objects・R2 でアカウント分離、契約の状態変化、暗号文の退避と削除を確認する。どちらも実サービスに接続しない。
