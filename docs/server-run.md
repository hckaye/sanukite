# Sanukite Server を起動する

[実装計画](../PLAN.md) · [同期方式](sync.md)

## LAN 内で使う

1. 単体版の ZIP または tar.gz を展開し、実行ファイルがあるフォルダーをターミナルで開く。Windows は `.\sanukite-server.exe`、Linux・macOS は `./sanukite-server` を実行する。Windows アプリの `windows-x64` と Linux アプリの `linux-x64` にも同じコマンドがある。実行に必要な SQLite、HTTPS と QR 表示は組み込み済み。
2. プライベート IPv4 が複数あれば接続する LAN を選ぶ。既定ポートは TCP 47173。同一サブネットからの接続だけを受け付ける。LAN がない場合はその PC 内の接続に限定する。
3. 既定の設定では初回に表示された招待文字列をクライアントに貼る。スマホと、カメラのある [Linux](linux.md#sanukite-server-の招待をカメラで読み取る) と [Windows](windows.md#sanukite-server-の招待をカメラで読み取る) の PC では招待 QR も使える（Windows 版は、カメラのある PC でまだ試していない）。PIN を入力したり「接続」を押したりする前に、表示された HTTPS の接続先が Server の画面と一致することを確認する。QR が折り返される場合は端末の幅を広げる。招待は 10 分間、1 回だけ有効。招待を見た人は対象 Vault に接続できるため、画面共有やログ収集を止めてから表示する。
4. 2 台目や期限切れの再発行は、同じ OS ユーザーが別の端末で `.\sanukite-server.exe pair` を実行する。既定の Vault は `main`。別の Vault 用には `.\sanukite-server.exe pair --vault 研究` を使う。未登録名なら新規作成になる。
5. 終了は Ctrl+C。同じコマンドで再起動すると前の LAN アドレス・ポート、Vault、接続端末を再利用する。保存先は起動時に表示される。アドレスを変える場合は `--bind 192.168.1.8 --port 47173` のように明示し、端末で再登録する。最初に指定した `--data` は全コマンドで共通にする。

`devices` で端末 ID・Vault 名・端末名を確認する。`revoke 3` で ID 3 を失効できる。端末に残る既存のコピーは消えない。パイプやファイルへの出力時に招待は既定で表示されない。`--show-invite` は機密データを保護できる自動試験だけに使う。

アプリは招待を使って端末を登録し、初回の送受信を確認する。接続先と件数を見てから開始する。確認を保留しても招待は使用済みになるので、同じ端末では同期画面から確認を再開する。

## 登録方法を選ぶ

起動時に `--auth` で新規登録に許可する方式を指定する。カンマで複数を並べると、どれか一つを選んで登録できる。すべての登録に OIDC を要求する場合は `--auth oidc` だけを指定する。

```sh
sanukite-server --auth qr,pin
sanukite-server --auth pin
sanukite-server --auth oidc --oidc-config ./oidc.json
sanukite-server --auth oidc,qr,pin --oidc-config ./oidc.json
sanukite-server --auth closed
```

上の各行は別々の起動例。新規環境の既定は `qr`。方式と OIDC 設定は Server の DB に保存され、指定なしの再起動で前回の設定を使う。JSON の変更を反映するには再度両方の引数を付けて起動する。変更時に未使用の招待はすべて失効する。**登録済みの端末は引き続き接続できる。** アカウントの削除や権限の変更時には `devices` で確認して `revoke` する。

新規端末の追加が済んだら `--auth closed` で起動すると、発行済みの未使用招待が失効し、新しい招待の発行も止まる。登録済みの端末だけが引き続き同期できる。端末を追加するときは、許可する方式を明示して再起動する。OIDC を再度許可する場合は設定ファイルも指定する。`closed` とほかの方式は同時に指定できない。

`--auth pin` だけを許可して初めて対話端末で起動すると、その場で最初の招待用の PIN を設定できる。既定の Vault は `main`。標準入出力が端末に接続されていない場合は入力を待たずに起動する。

追加の招待を発行するには、Server の実行中に同じ OS ユーザーが別の端末ウィンドウで以下を実行する。保存先を指定した場合は各コマンドに同じ `--data` を付ける。`pair` で方式を省略すると、QR が許可されていれば QR、1 方式だけならその方式を使う。PIN と OIDC の 2 方式だけを許可した場合は明示的に選ぶ。

| コマンド | アプリでの操作 |
| --- | --- |
| `sanukite-server pair --method qr` | iOS・Android と、カメラのある Linux・Windows で招待 QR を読み取るか、招待文字列を貼る。PIN 欄は空欄。 |
| `sanukite-server pair --method pin` | 発行者が非表示の入力欄で半角数字 6〜12 桁を 2 回入力する。QR も許可した Server では、文字列の代わりに招待 QR を読み取れる。PIN は別途入力する。 |
| `sanukite-server pair --method oidc --vault main` | 発行端末で指定された URL を開き、表示されたコードを照合してログインする。承認後に表示された使い切りの招待文字列を登録先に貼る。 |

招待の接続先は端末内で解析する。この時点では Server へ通信せず、招待は未使用のまま。招待を差し替えると入力済みの PIN は消える。接続先の表示だけでは招待の発行者や有効期限は確認できない。信頼できる発行者から直接受け取った招待だけを使う。

PIN は招待単位で設定し、招待文字列とは別経路で渡す。`--auth qr,pin` で起動して `pair --method pin` で発行した QR には PIN を含めない。読み取った後に PIN の入力が必要。`pair --method qr` は PIN なしで登録できるため、全員に PIN を要求するときは `--auth pin` を使う。保存するのはソルト付きの [Argon2id](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html) 検証用データ。5 回間違えるとその招待は使用できない。どの方式でも、登録成功または発行後 10 分で招待は失効する。以降は Vault と端末にひも付いた資格情報を使う。端末の資格情報や招待をチャット、チケット、ログに貼らない。

### 自前 OIDC の設定例

Vault 外の非公開ファイルに次の形式で設定する。実際の値は運用する認証基盤で確認する。[Device Authorization Grant](https://www.rfc-editor.org/rfc/rfc8628) を許可した公開クライアントと、アクセストークンで取得できる [UserInfo](https://openid.net/specs/openid-connect-core-1_0.html#UserInfo) の JSON 応答が必要。クライアントシークレットは不要。

```json
{
  "device_url": "https://id.example.org/oauth/device/code",
  "verification_origin": "https://id.example.org",
  "token_url": "https://id.example.org/oauth/token",
  "userinfo_url": "https://id.example.org/userinfo",
  "client_id": "PUBLIC_CLIENT_ID",
  "scope": "openid",
  "subjects": { "main": ["AUTHORIZED_SUBJECT_ID"] }
}
```

`subjects` のキーは Vault 名。値は設定した認証基盤の `sub` の許可リスト。メールアドレスで照合しない。必要なら `audience` を追加できる。`verification_origin` は確認画面の HTTPS オリジンで、末尾のスラッシュやパスを付けない。認証先の QR 表示も併用する場合は `qr` を許可する。その場合、通常の招待 QR だけでも端末を登録できることに注意する。

現在は管理端末で本人確認を済ませて招待を発行する構成。登録するアプリから Server の URL だけを指定して直接 OIDC にログインする機能はない。公式 Sync の QR は [別端末で公式アカウントを承認する方式](official-sync-run.md#公式アカウントとqrログイン) を使う。

旧版を使っている場合は、バックアップを作成して先に Server を更新する。確認画面は `/v1/heads` で各ファイルの最新の情報だけを取得する。現行クライアントは `/v1/changes` に `current=1` を付け、途中の古い版を省いて受信する。旧クライアント向けに従来の変更履歴も保持している。

## 配置と復旧

- 管理者は本文、添付、ファイル名、履歴を読める。独自のルート証明書を招待に含め、クライアントは指紋を照合し、その接続だけで [rustls の証明書ストア](https://docs.rs/rustls/latest/rustls/struct.RootCertStore.html)に登録する。OS の証明書設定は変更しない。LAN 用のサーバー証明書は起動時に生成し 365 日間有効。長期稼働時は期限内に再起動する。
- データは私有のローカルディスクに置く。Windows は当該アカウントのみがアクセスできるフォルダを選ぶ。Unix の既存保存先は権限 700 が必要。端末資格情報と招待の保存はハッシュ値。秘密鍵を含む DB やバックアップは公開・同期対象から外す。
- 1 ファイル最大 50 MiB。各変更を Vault ごとの連番で記録する。削除は削除記録を残す。現状は全版を保持するため、ディスク空き容量を監視する。空き容量がなくなると、Server は変更の受信に HTTP 500 を返し、ほかの端末への配信は続ける。端末は変更を未送信のまま保持し、空きができた後の同期で送る。サーバーへの接続失敗時もローカルに未送信分を残す。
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

エディタや .NET アプリをビルドせずに Server だけを作成できる。ビルド環境には Rust と対象 OS のネイティブ C コンパイラーが必要。リポジトリ直下で以下を実行する。

```sh
cargo test -p sanukite-server -p sanukite-transport
cargo build --release --locked -p sanukite-server
```

実行ファイルは `target/release` に出力される。配布用の単体アーカイブが必要な場合は PowerShell 7.4 以上から `./scripts/package-server.ps1 -Build` を実行する。Windows では [C ランタイムの静的リンク](https://doc.rust-lang.org/reference/linkage.html#static-and-dynamic-c-runtimes)を指定する。出力は `dist/Sanukite-Server-<OS>-<CPU>` の ZIP（Windows）または tar.gz（Linux・macOS）。実行ファイル 1 個と、この手順書、ライセンスと依存物の表示だけを同梱する。起動に PowerShell は不要。

`./scripts/package-server.ps1` は既に作成済みのネイティブ Release を使う。Windows で `./scripts/linux-cross.ps1 -Release` を実行済みの場合は `./scripts/package-server.ps1 -LinuxCross` で Linux x64 版をまとめる。

Windows の LLVM-MinGW 環境で外部 libunwind.dll への依存を除くには、リポジトリのルートで次を実行する。

```powershell
. ./scripts/rust-env.ps1
cargo rustc --release -p sanukite-server --bin sanukite-server -- -Ctarget-feature=+crt-static
llvm-objdump -p target/release/sanukite-server.exe | Select-String 'DLL Name'
```

Windows x64 のループバック試験では HTTPS と WebSocket を実際に使用する。招待の再利用、失効、別サーバーの証明書、競合、再送、空本文と削除、バイナリ、復元を確認する。異なる端末間の LAN 接続、カメラ読み取り、実機での遅延は別途検証が必要。OS 別の結果は [引き継ぎ](../HANDOFF.md) で管理する。
