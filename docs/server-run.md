# Sanukite Server を起動する

[実装計画](../PLAN.md) · [同期方式](sync.md)

## LAN 内で使う

1. Windows では PowerShell で `dist/windows-x64` を開き、`.\sanukite-server.exe` を実行する。Linux・macOS のソースビルドでは `./sanukite-server` を使う。SQLite、HTTPS、QR 表示を組み込んでいる。
2. プライベート IPv4 が複数あれば接続する LAN を選ぶ。既定ポートは TCP 47173。同一サブネットからの接続だけを受け付ける。LAN がない場合はその PC 内の接続に限定する。
3. 初回に表示された招待文字列をクライアントに貼る。端末の QR 読み取りが使えれば画面のコードを読み取ってもよい。QR が折り返される場合は端末の幅を広げる。招待は 10 分間、1 回だけ有効。招待を見た人は対象 Vault に接続できるため、画面共有やログ収集を止めてから表示する。
4. 2 台目や期限切れの再発行は、同じ OS ユーザーが別の端末で `.\sanukite-server.exe pair` を実行する。既定の Vault は `main`。別の Vault 用には `.\sanukite-server.exe pair --vault 研究` を使う。未登録名なら新規作成になる。
5. 終了は Ctrl+C。同じコマンドで再起動すると前の LAN アドレス・ポート、Vault、接続端末を再利用する。保存先は起動時に表示される。アドレスを変える場合は `--bind 192.168.1.8 --port 47173` のように明示し、端末で再登録する。最初に指定した `--data` は全コマンドで共通にする。

`devices` で端末 ID・Vault 名・端末名を確認する。`revoke 3` で ID 3 を失効できる。端末に残る既存のコピーは消えない。パイプやファイルへの出力時に招待は既定で表示されない。`--show-invite` は機密データを保護できる自動試験だけに使う。

アプリは招待を使って端末を登録し、初回の送受信を確認する。接続先と件数を見てから開始する。確認を保留しても招待は使用済みになるので、同じ端末では同期画面から確認を再開する。

旧版を使っている場合は、バックアップを作成して先に Server を更新する。確認画面は `/v1/heads` で各ファイルの最新の情報だけを取得する。現行クライアントは `/v1/changes` に `current=1` を付け、途中の古い版を省いて受信する。旧クライアント向けに従来の変更履歴も保持している。

## 配置と復旧

- 管理者は本文、添付、ファイル名、履歴を読める。独自のルート証明書を招待に含め、クライアントは指紋を照合し、その接続だけで [rustls の証明書ストア](https://docs.rs/rustls/latest/rustls/struct.RootCertStore.html)に登録する。OS の証明書設定は変更しない。LAN 用のサーバー証明書は起動時に生成し 365 日間有効。長期稼働時は期限内に再起動する。
- データは私有のローカルディスクに置く。Windows は当該アカウントのみがアクセスできるフォルダを選ぶ。Unix の既存保存先は権限 700 が必要。端末資格情報と招待の保存はハッシュ値。秘密鍵を含む DB やバックアップは公開・同期対象から外す。
- 1 ファイル最大 50 MiB。各変更を Vault ごとの連番で記録する。削除は削除記録を残す。現状は全版を保持するため、ディスク空き容量を監視する。サーバーへの接続失敗時もローカルに未送信分を残す。
- 停止後、下記の順で [SQLite Backup API](https://www.sqlite.org/backup.html) によるスナップショットを作成し、別ディレクトリへの復旧を確認する。出力先には新しいディレクトリ名を指定する。公開用に別途用意した証明書と秘密鍵は独立して保護する。

```powershell
.\sanukite-server.exe backup D:\private\snapshot-01
.\sanukite-server.exe --data D:\private\restored-01 restore D:\private\snapshot-01
.\sanukite-server.exe --data D:\private\restored-01 --bind 127.0.0.1
```

復元時には DB を点検し、端末・招待をすべて失効、ルート証明書と Vault ID を更新する。以前のカーソルは再利用できない。再登録と全件照合を行い、未送信分がある端末と内容を比較してから旧保管先の扱いを決める。古いサーバーと復元先を同時に本番運用しない。

## 公開する場合

公開先の DNS、TLS、更新、ファイアウォール、アクセス制限は管理者が用意する。以下は構成例。実サービスへの接続は未検証。

- 同一ホストのリバースプロキシで TLS を終端する場合は `sanukite-server --public-url https://notes.example.org`。背後の HTTP は 127.0.0.1:47173 に限定される。プロキシは Authorization、WebSocket、50 MiB 以上の本文を通し、認証情報と本文をログから除外する。
- 公開証明書で直接 TLS を終端する場合は `sanukite-server --public-url https://notes.example.org --bind 0.0.0.0 --port 443 --cert fullchain.pem --key private.pem`。公開時は同一サブネット制限を解除する。WebPKI の信頼ルートを使用し、公開 URL は末尾スラッシュやパスを付けず指定する。再起動時も公開オプションの再指定が必要。

## ソースからビルド

```sh
cargo test -p sanukite-server -p sanukite-transport
cargo build --release -p sanukite-server
```

Windows の LLVM-MinGW 環境で外部 libunwind.dll への依存を除くには、リポジトリのルートで次を実行する。

```powershell
. ./scripts/rust-env.ps1
cargo rustc --release -p sanukite-server --bin sanukite-server -- -Ctarget-feature=+crt-static
llvm-objdump -p target/release/sanukite-server.exe | Select-String 'DLL Name'
```

Windows x64 のループバック試験では HTTPS と WebSocket を実際に使用する。招待の再利用、失効、別サーバーの証明書、競合、再送、空本文と削除、バイナリ、復元を確認する。異なる端末間の LAN 接続、カメラ読み取り、実機での遅延、他 OS のビルドは別途検証が必要。
