# Linux デスクトップ

[全体計画](../PLAN.md) ｜ [同期](sync.md) ｜ [Windows と共通の AI・公式同期設定](windows.md)

GTK 4 と GtkSourceView 5 を使う Rust クライアント。本文と索引、保存、同期、提案の承認は Rust コアを直接呼び出す。Windows ホストから [クロスビルド](../scripts/linux-cross.ps1) した開発版を QEMU 上の Debian 12 と Ubuntu 24.04 で起動し、[自動試験](#自動試験)の操作が通ることを確認した。IBus と Fcitx 5 での日本語入力、Wayland での入力とクリップボードは、CI の Ubuntu 24.04 で[試験している](#日本語入力と-wayland-の試験)。実機での性能と、実機の GNOME や KDE のセッションでの確認は別途必要。

開発版のアーカイブを使う場合は Linux 上で `tar -xzf Sanukite-Linux-x64.tar.gz` を実行し、`linux-x64` ディレクトリで `./sanukite-desktop` を起動する。Ubuntu 24.04 では `libgtk-4-1`、`libgtksourceview-5-0`、`libsecret-tools`、`bubblewrap` を利用する。HTML アプリの表示には `libwebkitgtk-6.0-4` も使う。実行権限はアーカイブ内に設定済み。初回は Vault のコピーで試す。Ubuntu 24.04 で外部拡張と HTML アプリを使うには、先に [AppArmor のプロファイル](#ubuntu-2404-の-apparmor-プロファイル)を入れる。

Debian 12 と Ubuntu 24.04 では、[`.deb` パッケージ](#debian-と-ubuntu-のパッケージ)を作って入れることもできる。アプリの一覧への登録と AppArmor のプロファイルの設定は、パッケージが行う。

## ビルドと起動

Ubuntu 24.04 相当、GTK 4.8 以上と GtkSourceView 5 の開発ヘッダー、Rust stable、C ビルド環境、pkg-config を用意する。外部拡張の隔離に bubblewrap、同期の認証情報の保管に libsecret-tools およびロック解除済みの Secret Service が必要。

```sh
sudo apt install build-essential pkg-config libgtk-4-dev libgtksourceview-5-dev libsecret-tools bubblewrap
cargo build --locked --release --manifest-path apps/linux/Cargo.toml
cargo build --locked --release -p sanukite --bin sanukite-plugin
install -m 755 target/release/sanukite-plugin apps/linux/target/release/
apps/linux/target/release/sanukite-desktop
```

初回はホームディレクトリの Sanukite を開く。引数に任意の Vault を指定できる。上部の Vault 名を押してフォルダーを選ぶ。最近の Vault、タブ、カーソル、スクロール、接続先の表示名と許可済みの拡張一覧はアプリのデータ領域に保持する。接続用の秘密情報は `secret-tool` を使い Secret Service に保管する。

## Debian と Ubuntu のパッケージ

`dist/linux-x64` にあるリリースビルドから、署名のない `.deb` を作る。[スクリプト](../scripts/package-deb.ps1)は PowerShell 7.4 以上だけで動き、Debian のツールは使わない。

```powershell
pwsh -NoProfile -File scripts/linux-cross.ps1 -Release
pwsh -NoProfile -File scripts/package-deb.ps1
```

出力は `dist/sanukite_<版>_amd64.deb`。版は `-Version` で指定できる。指定しないと、`apps/linux/Cargo.toml` の版に `~dev.` と最新コミットの日時（UTC）を付ける。`dpkg` は、この版を同じ番号の正式な版より古いものとして扱う。

できたファイルを Linux に移して入れる。`apt` は足りない依存も一緒に入れる。

```sh
sudo apt install ./sanukite_*_amd64.deb
sanukite isolation
```

| 入るもの | 場所 |
| --- | --- |
| 4 つのプログラム | `/usr/lib/sanukite`。拡張を動かす `sanukite-plugin` を隣のプログラムが探すので、1 か所にまとめる |
| `sanukite`、`sanukite-desktop`、`sanukite-server` のコマンド | `/usr/bin` からのリンク |
| アプリの一覧の項目とアイコン | `/usr/share/applications` と `/usr/share/icons/hicolor`。図柄は Android 版と同じ |
| 手順書、ライセンス、依存物の表示 | `/usr/share/doc/sanukite` |
| [AppArmor のプロファイル](#ubuntu-2404-の-apparmor-プロファイル) | `/etc/apparmor.d/usr.lib.sanukite`。AppArmor 4.0 の書式がある環境だけに入れ、AppArmor が動いていれば読み込む |

GTK 4 と GtkSourceView 5 は必須の依存とし、最低の版は Debian 12 に合わせた。`bubblewrap`、`libsecret-tools`、`libwebkitgtk-6.0-4` は推奨の依存である。無くてもノートの編集はできるが、順に、外部拡張、同期、HTML アプリが使えない。Debian 12 の AppArmor 3.0 は、このプロファイルが指定する `abi/4.0` を持たず、読み込みがエラーになる。プロファイルがなくても拡張を隔離できるので、Debian 12 には入れない。

プロファイルはパッケージを更新するたびに置き換わる。自分の設定は `/etc/apparmor.d/local/usr.lib.sanukite` に書く。アーカイブ用の手順で入れた `/etc/apparmor.d/sanukite` とは名前が違うので、両方あっても互いに書き換えない。`sudo apt remove sanukite` は、プログラムとプロファイルを取り除く。ノートとアプリのデータ領域は消さない。

[導入の試験](../scripts/linux-package.sh)は、[QEMU のゲスト](#自動試験)で各ディストリビューションの `dpkg` を使う。Ubuntu 24.04 のゲストは、カーネルも Ubuntu の 6.8.0-155 にする。

```powershell
pwsh -NoProfile -File scripts/linux-smoke.ps1 -Prepare -Package -Accel whpx
pwsh -NoProfile -File scripts/linux-smoke.ps1 -Prepare -Package -Ubuntu -Accel whpx
```

1. ゲストにあるパッケージの名前と版を `dpkg` の一覧に載せ、GTK だけを除いた一覧では導入を断ることを見る。
2. 導入し、ファイルのハッシュ、所有者、リンク、`.desktop` の書式を確かめる。Ubuntu では、プロファイルが読み込まれ、別の場所に写した同じプログラムは拡張を隔離できないことも見る。
3. 一般ユーザーで `sanukite isolation` を実行し、`/usr/bin` から起動したウィンドウのクラスが `.desktop` の記述と一致することを見る。続けて、入れたプログラムで[操作試験](#自動試験)を実行する。
4. 同じパッケージを入れ直し、削除する。導入前になかったファイルが残っていれば失敗にする。

`apt` での導入、GNOME や KDE のアプリの一覧での表示、Debian 12 と Ubuntu 24.04 以外の版では試していない。

## Ubuntu 24.04 の AppArmor プロファイル

Ubuntu 24.04 では、AppArmor のプロファイルで許可されていないプログラムが一般ユーザーの権限でユーザー名前空間を作っても、その中で特権の要る操作ができない。Sanukite は外部拡張を bubblewrap で隔離し、WebKitGTK も HTML を描画するプロセスを bubblewrap で隔離する。bubblewrap は作った名前空間の中でネットワークを設定するので、プロファイルがないとここで失敗し、外部拡張の実行と HTML アプリの表示ができない。ノートの編集、検索、同期、同梱コマンドはプロファイルがなくても使える。

[同梱のプロファイル](../apps/linux/sanukite.apparmor)は、`sanukite` と `sanukite-desktop` にユーザー名前空間の利用を許可し、ほかの動作は制限しない。Ubuntu がほかのアプリケーション向けに入れているプロファイルと同じ書き方にした。[パッケージ](#debian-と-ubuntu-のパッケージ)で入れた場合、次の手順は要らない。アーカイブを使う場合は、展開した `linux-x64` ディレクトリで実行する。

```sh
sed "s#@DIR@#$PWD#" sanukite.apparmor | sudo tee /etc/apparmor.d/sanukite > /dev/null
sudo apparmor_parser --replace /etc/apparmor.d/sanukite
./sanukite isolation
```

最後のコマンドが「拡張を隔離して実行できます。」と表示すれば、外部拡張を隔離して動かせる。失敗したときは bubblewrap 自身のメッセージも表示する。プロファイルはプログラムの絶対パスに結び付くので、ディレクトリを移したら同じ手順をやり直す。

ソースからビルドした場合は、リポジトリの直下で 1 行目を次に替える。CLI のある `target/release` と、クライアントのある `apps/linux/target/release` の両方が対象になる。

```sh
sed "s#@DIR@#$PWD/{target,apps/linux/target}/release#" apps/linux/sanukite.apparmor | sudo tee /etc/apparmor.d/sanukite > /dev/null
```

プロファイルがない状態では、外部拡張の実行は「bubblewrap がサンドボックスを開始できません」で始まるメッセージを返す。HTML アプリのウィンドウは同じ理由を上部に表示し、ソースの編集と保存だけができる。WebKitGTK は描画プロセスを起動できないとクライアントごと終了するので、Sanukite は HTML を表示する前に bubblewrap を一度動かして確かめている。

確認したのは Ubuntu 24.04 のカーネル 6.8.0-155 と、同じ版の AppArmor の設定を入れた QEMU のゲストである。プロファイルがあれば、一般ユーザーで[自動試験](#自動試験)がすべて通った。24.04 より後の Ubuntu と、ほかのディストリビューションの AppArmor や SELinux の設定では試していない。

## 主な操作

- Ctrl+N で新規作成、Ctrl+S で保存、Ctrl+W でタブを閉じる。F2 で名前や場所を変更する。
- Ctrl+O で検索、Ctrl+P でコマンドを検索。Ctrl+K でリンク候補を表示し、右ペインからリンク先へ移動する。F11 で集中モードを切り替える。
- 検索結果は 50 件ずつ表示する。1〜2 文字の検索でも一覧の「前へ」「次へ」または Ctrl+Page Up／Down でページを移動できる。検索欄で Ctrl+G、Ctrl+Shift+G を使って候補を選び、Enter で開く。Alt+左で元のノートとカーソル位置、検索語、結果のページ、候補の選択と一覧のスクロール位置を復元する。戻り先のノートが削除されていれば、その前に開いていたノートに戻る。
- ほかのプログラムが Vault にノートを加えたり、ノートを消したりすると、一覧と検索に反映される。クライアントは Vault のフォルダーを、`.` で始まるものを除いて 1,024 個まで見張る。それより多いフォルダーの中の変更は、F5 の「索引を更新」で反映する。開いていないノートの本文だけが書き換えられた場合も、検索に反映するには F5 を使う。
- 上部のモードメニューから原文、ライブ、左右に分割、閲覧を選ぶ。Ctrl+E は閲覧と直前の編集モードを切り替える。Ctrl+Shift+E で原文とプレビューを左右に並べる。境界はドラッグで調整できる。
- ライブ表示では `[ ]` や `[x]` をクリックするとタスクの状態が切り替わる。編集欄ではタスクの行で Ctrl+Enter、またはコマンドの「タスクの状態を切り替え」を使う。リンク上の Ctrl+Enter はリンクを開く。変更は Ctrl+Z で一度に取り消せる。コードブロック内の記号や閲覧欄は変更しない。
- F2 で改名後、参照先を特定できるリンクがあれば更新案が開く。変更するノートを選び、提案と現在の内容を確認して承認する。改名とリンクの承認は別々に行う。
- 「下書き・履歴」は過去の版や競合した下書きを別のノートに回収する。Sanukite Sync との接続中は、現在のノートの暗号化履歴も選択できる。本文の復号は端末で行う。同期の設定、認可の更新、競合の解決は右下の状態表示から開く。
- 自前サーバーは招待文字列で接続する。OS 同期フォルダーは通常のローカルフォルダーとして開く。各社 API には登録済みアプリの設定が必要。公式の試験環境は [PC 共通の手順](windows.md) に従う。
- 「AI」で Codex、Claude Code、Gemini CLI のいずれかを選び、依頼内容を入力して送信する。直前の回答を選択範囲への変更案として確認し、承認・却下できる。「アプリ作成」を有効にして依頼すると、回答に含まれるファイルを「生成されたファイルを確認」から差分で確認して保存できる。

## HTML アプリとソース

ファイル一覧には Vault 内の HTML・CSS・JavaScript・JSON も出る。一覧、コマンドの「HTML アプリとソースを開く」、ノート内のリンクから開くと、アプリごとに別のウィンドウを使う。「ソース」でエディタに切り替え、Ctrl+S で保存する。操作と許可の流れは [Windows 版](windows.md#html-アプリとソース)と同じで、「この版を実行…」「停止」「ノートを選ぶ」「許可を取り消す」をウィンドウ上部に置いている。

HTML の表示には WebKitGTK 6.0 を使う。ビルドには不要で、HTML を開いたときに `libwebkitgtk-6.0.so.4` を読み込む。Debian と Ubuntu では次のパッケージで入る。見つからない場合はソースの編集だけができ、必要なパッケージを画面に表示する。ほかのディストリビューションのパッケージ名は確認していない。

```sh
sudo apt install libwebkitgtk-6.0-4
```

スクリプトを動かす前に、試験用のページからループバックの TCP と UDP へ接続を試み、どれも届かないことを確かめる。WebRTC を含む WebKitGTK や、5 秒以内に結果が返らない環境では、通信を止められると確認できないため、スクリプトを止めたまま表示する。

[自動試験](#自動試験)が、次の 2 つの組み合わせで表示、許可、ノートの選択、変更提案の承認、ファイル変更による停止までを通している。どちらも QEMU のゲストで、実機では動かしていない。

| ゲスト | GTK | WebKitGTK |
| --- | --- | --- |
| Debian 12 | 4.8.3 | 2.50.6 |
| Ubuntu 24.04 | 4.14.5 | 2.52.6 |

実行の許可と提案の確認のダイアログでは、開いた直後にキーボードの操作先になる部品が GTK の版で違った。GTK 4.14.5 は最初のテキスト、GTK 4.8.3 は最初のボタンになる。そこで、実行の許可では「キャンセル」、提案の確認では一覧の先頭を、クライアントが明示して選んでいる。

## 選択範囲で拡張を使う

本文を選択して Ctrl+P を押し、`taskList` で「選択した未完了タスクの一覧」を開く。選択範囲の先頭から数えた行番号とタスク名を最大 100 件表示する。スクロールして内容を確認し、Esc または「閉じる」で編集に戻る。ノートの本文や Undo 履歴は変わらない。別の同梱コマンド「中黒を Markdown の箇条書きに変換」は置換を提案し、適用前に差分を表示する。

外部拡張は Ctrl+P の「JavaScript 拡張」で選ぶ。[SDK v1](plugins.md) の `selection.read` 権限だけで一覧を返せる。タイトルと説明をプレーンテキストとして表示する。置換を提案する拡張には `selection.propose` 権限も必要。

## 外部サービスに接続する

右下の状態表示から同期先を選ぶ。[アプリの登録情報](providers.md) が設定されている場合は、接続先を指定して「ブラウザーで認証」を押す。未設定の場合や別のアプリを使う場合は「詳細設定」からクライアント ID と登録済みの転送先を入力する。

- Dropbox と OneDrive は Vault 名を同期フォルダー名の候補にする。既存フォルダーを使うときは新規作成にチェックを入れない。
- GitHub は初期コミットのある非公開リポジトリを `所有者/名前` で指定する。ブラウザーで GitHub のデバイスコードを入力してから「承認しました」を押す。削除後も Git 履歴に本文が残る。
- Google Drive と Box はフォルダー ID を指定する。Box ではトークン交換先が必須。中継サービスに認証コードと更新用トークンを渡すため、表示された HTTPS の接続先を確認してから許可する。

GitHub を除く各社と公式同期では、`http://127.0.0.1:47838/callback` など、登録したループバック IP とポートで最長 3 分間だけ応答を待つ。IPv6 の `[::1]` も使える。待機をキャンセルすると受信を終了する。ポート使用中はブラウザーを開かない。HTTPS や独自スキームを登録した場合は認証後の転送先 URL 全体を手動で貼り付ける。転送先 URL やデバイスコードを第三者と共有しない。

## Sanukite Server の招待をカメラで読み取る

同期先で Sanukite Server を選ぶと、招待文字列の欄の下に「招待 QR を読み取る」ボタンが出る。ボタンは、利用者が開けるカメラが 1 台以上あるときだけ表示する。カメラがない PC では、招待文字列を貼り付ける。

ボタンを押すと、カメラの画像を左右反転して映すウィンドウが開く。Server が表示した招待 QR を映すと、ウィンドウが閉じ、読み取った招待が欄に入る。その後の操作は貼り付けたときと同じで、表示された接続先を確かめてから「接続」を押す。招待でない QR を映したときは、その旨を表示して読み取りを続ける。カメラが 2 台以上あるときは、「別のカメラに切り替える」を押すたびに次のカメラへ替わる。同じ名前のカメラは、名前の後ろにデバイス名（`video0` など）を付けて区別する。

カメラは Video4Linux（V4L2）で直接扱うので、追加のパッケージは要らない。カメラとして扱うのは、`/dev/video*` のうち、映像の取り込みとストリーミングに対応していて、利用者が読み書きできるデバイスである。画像は 1280×720 を求め、圧縮されていない YUYV、UYVY、NV12、YU12、GREY のどれかで受け取る。カメラがいま設定されている形式がこの 5 つの中にあれば、それを最初に求める。5 つのどれも出さないカメラでは、形式を読み取れないと表示する。受け取った画像は、プロセスの中で表示と QR の検出に使って捨てる。ファイルに保存せず、どこにも送信しない。QR の解読には [rqrr](https://github.com/WanzenBug/rqrr) を使う。ウィンドウを閉じるか、別のカメラに切り替えると、使っていたカメラを放す。

確かめたのは、[仮想カメラを使う自動試験](#仮想カメラで招待-qr-を読み取る)の範囲である。実際のカメラでは試していない。

## 初回同期と同期の状態

接続後に「同期する内容を確認」が開く。初回に端末から送るのか、同期先から受け取るのか、両方の内容を統合するのかを、保存先・件数・容量と合わせて確認する。Sanukite Sync の同期先は暗号化後の容量で、件数と容量には削除記録も含まれる。パスの重複は最大 10 件を例示し、内容が異なる場合は競合として保留する。

「同期を開始」を押すまで、自動同期と Server からの変更通知は開始しない。キャンセルしてアプリを再起動しても確認待ちを維持する。右下の状態表示から確認画面を開き直せる。

接続中に右下の状態表示を押すと、端末上の送信待ちと競合の件数、対象ファイルの操作・容量・保留理由を最大 50 件まで表示する。「設定・解除」で競合、下書き、認可や契約を管理する。解除前に未送信件数を確認する。解除しても端末のファイルと同期先の原本は残る。Sanukite Sync の自動更新は別途購入元で停止する。契約満了後の書き出し期間は 30 日間。

## Markdown の表示

ライブ表示では、見えている範囲とその前後を対象に GtkSourceView のテキストタグを使う。見出し、強調、リンク、チェック項目などに書式を付け、カーソルや選択範囲がある行では Markdown 記号を表示する。入力変換中は装飾を更新しない。非表示にした記号も含めて原文を保存する。装飾した範囲の両端を GTK のマークで追跡し、入力で位置が変わってもその範囲だけを更新する。

閲覧・分割のプレビューは、入力欄から独立した読み取り専用の GTK テキスト欄。チェック項目はチェックボックス記号になり、ノートへのリンクはクリックできる。画像は Vault 内の PNG と JPEG のみを対象に、1 ノートにつき先頭の画像参照 8 件までを縮小表示する。上限は 1 件 5 MiB 未満、各辺 8,192 ピクセル、総画素数 1,600 万。外部 URL を読み込まず、取得できない画像の記述はそのまま残す。

ライブ表示とプレビューは、現在の画面とその前後に絞り、1 回の更新で最大 800 件の装飾を適用する。チェック記号も表示範囲に入ったときに変換する。スクロールするたびに表示範囲を更新するため、ノート末尾でも同じ方式で表示できる。

入力が 320 ミリ秒途切れると、同じ編集内容のコピーを自動保存と Markdown 解析で共有する。キーボード入力ごとの全文取得は行わない。解析、表示位置の計算、並べ替えはワーカースレッドで処理する。UTF-8 のバイト位置と GTK の文字位置を対応させるため、256 バイトおきに直前の文字境界と文字数を記録する。解析中に本文が変わった場合は古い結果を適用しない。保存では共通コアによる下書き保存と版の照合を行う。

## 自動試験

`cargo test --locked --manifest-path apps/linux/Cargo.toml` で、転送先と state の照合、無関係な要求の拒否、ループバック受信を検証する。外部サービスへ通信せず、テスト用の応答を使う。

[GTK の操作試験](../scripts/linux-smoke.sh) は Xvfb 上で実際のアプリを開き、一時 Vault を使う。実行中のデスクトップにキー入力を送らないよう、専用の Xvfb で実行する。

Debian 12、Linux 6.1.0-50-amd64、QEMU 11.2.0 の組み合わせで次の試験に合格した。

- xdotool による GTK へのキー入力、新規ノートの保存、検索結果への移動、別の検索後に戻って同じ位置に追記、復元した検索語で再移動。
- タスクを Ctrl+Enter で切り替え、Ctrl+Z で一度に戻す。コードブロック内の記号を保持する。ローカル PNG とタスクを含むノートで分割・閲覧のショートカットを実行し、閲覧時に入力が拒否され、編集再開後に見出し・タスク・画像の Markdown が保持されることを確認。画像の見え方は実機で確認する。
- 保存した Markdown の CLI からの読み出し、プロセス終了後の再起動、同じノートへの追記。
- QuickJS ワーカーが返す置換と一覧の JSON を照合する。GTK のコマンドから未完了タスクの一覧を開き、コードブロック内の記号が対象外で、閉じても本文が変わらず直前の編集を取り消せることを確認する。
- ループバック上の Sanukite Server に一時 Vault を 2 つ招待する。CLI で初回承認前に送受信が止まることを確認し、同期状態・送信側と受信側の件数を照合して承認する。TLS 経由でノート 2 件と PNG 1 件を同期し、本文と画像の一致、未送信 0 件、競合 0 件を確認する。
- 別の一時 Vault で 202 件のノートを検索し、5 ページ目の本文だけが一致する候補を開く。検索語を変えてから戻り、同じ候補を開けること、前ページ移動と 2 文字での再検索を確認する。
- 1 MiB の日本語ノートで最後のタスクを切り替え、1 回の Undo と分割表示での追記を行う。絵文字、結合文字、CRLF を含む本文をバイト単位で比較する。
- Vault に置いた HTML アプリをコマンドから開く。許可の前はスタイルシートだけが効き、スクリプトは動かない。Ctrl+R で開いた確認から「この版を実行」を選ぶとスクリプトが動き、ページが求めたノートを選ぶと、ページの変更提案が「提案と変更」に出る。承認するとノートに 1 行が加わり、ページに保存の通知が届く。アプリのファイルを外から書き換えるとスクリプトが止まり、静的な表示に戻る。ページは fetch、画像、WebSocket、sendBeacon、XHR、リンクの ping でループバックの待ち受けに接続を試みるが、最初から最後まで 1 件も届かない。ウィンドウを閉じると WebKitGTK の描画プロセスは残らない。
- 別の一時 Vault で `[[` に続けてノート名の先頭を入力し、Tab で最初の候補を挿入する。同じ入力のあと Escape で候補を消すと、Tab は候補を挿入しない。`![[pixel.png]]` の上で Ctrl+Enter を押すと、試験が PNG の既定に登録したプログラムに、Vault 内のファイルのパスが渡る。3 つのノートからリンクされたノートを F2 で改名し、「提案と変更」でグループを選んで承認すると、3 つのノートのリンクが新しい名前に変わる。
- コマンドパレットの絞り込み欄に文字を入力し、Escape でパレットが閉じることを確認する。
- 同じノートをもう一度改名し、出てきたリンク更新案を「提案と変更」で却下する。3 つのノートのリンクは変わらない。続けてパレットから「承認の取り消し」を開き、先の一括承認を取り消すと、3 つのノートのリンクが最初の名前に戻る。
- 開いているノートのファイルを、ほかのプログラムが同じ名前の新しいファイルで置き換える。未保存の入力がなければ、クライアントは置き換え後の内容を読み込み、続けて入力して保存しても置き換えた内容が残る。キー入力が続いているあいだにファイルが書き換えられた場合は、ファイルは書き換えられた内容のまま残り、入力した本文は下書きとして残る。「下書き・履歴」を実行すると、手元の本文を別のノートとして保存できる。
- ほかのプログラムが、ノート 2 件と、新しいフォルダーの中のノート 1 件を Vault に加える。F5 を押さなくても、3 件とも検索して開ける。続けて 2 件目を消してから Alt+左を押すと 1 件目に戻り、3 件目のタブを Ctrl+W で閉じても 1 件目が開く。
- 大小文字だけが異なる 2 つの名前（`Case.md` と `case.md`）を持つ Vault では、コアが一覧の取得を断り、ファイル名を示す。クライアントはその Vault でも新しいノートを保存でき、2 つのファイルを変更しない。片方の名前を変えると一覧を取得できる。この状態は、大小文字を区別するファイルシステムでしか作れない。
- 256 KiB の tmpfs を Vault にして、収まらない大きさの本文を CLI で保存する。保存は失敗を返し、ノートは元の内容のまま残り、ノートの隣に書きかけのファイルは残らない。保存しようとした本文は下書きに残る。下書きを置くアプリの保存領域は Vault の外にある。同じ基準版で小さい本文を保存し直すと成功する。
- 16 MB のノートを保存している CLI のプロセスを、SIGKILL で 30 回終了させる。終了までの待ち時間は、名前の置き換えが済んでいなかった最長の値と、済んでいた最短の値のあいだに取り、置き換えの時点に寄せる。どの回でも、ノートは古い本文か新しい本文のどちらかと全体が一致する。書き込みと置き換えのあいだで終了した回は、書きかけのファイルがノートの隣に残る。Vault を開き直した後は、フォルダーにノート以外のファイルが残らない。
- 2 つ目の Server を起動し、保存先を 6 MiB の tmpfs に置く。8 MB のノートを送ると、Server は HTTP 500 を返す。ノートは端末に未送信のまま残り、Server はほかの端末の同期に応え続ける。tmpfs を広げてから同期すると、ノートが送られて相手の端末に届く。
- 同じ Server を、6 MB のノートを受信している最中に SIGKILL で 8 回終了させる。同じポートで起動し直した後の同期で、同じ変更が送り直され、相手の端末に同じ内容が届く。待ち時間は、Server が応答する前に終了した回の次は長く、応答した後だった回の次は短くする。
- 別の一時 Vault を開き、パレットの「同期先」から Sanukite Server を選んで招待を入力する。「同期する内容を確認」で承認するまでは送受信がなく、承認するとノートと PNG が届く。クライアントは認証情報を `secret-tool` で保管する。クライアントを終了してから相手側でノートを書き、起動し直すと、保管した認証情報でそのノートを受信する。
- 認証情報を保管したキーリングをロックしてから、クライアントを起動する。キーリングがパスワードを尋ねるウィンドウを出す。ウィンドウが出ているあいだ、クライアントは終了せず、相手側の変更を受信しない。試験がパスワードを入力するとキーリングが開き、変更が届く。
- カメラを 2 台持つゲスト（[`-Camera`](#仮想カメラで招待-qr-を読み取る)）で、もう 1 つの一時 Vault を開き、Sanukite Server のダイアログで「招待 QR を読み取る」を押す。1 台目のカメラには招待でない QR を映してあり、読み取りのウィンドウは開いたままで、クライアントは 1 台目だけから画像を受け取り続ける。「別のカメラに切り替える」を押すと、クライアントは 1 台目を放し、2 台目に映した招待 QR を読み取ってウィンドウを閉じ、2 台目も放す。2 台目の画像の形式を UYVY、NV12、YU12、GREY に替えて、同じ読み取りを 4 回繰り返す。最後に開いたウィンドウを「キャンセル」で閉じても、読み取った招待は欄に残る。「接続」を押して初回の同期を承認すると、ノートが届き、Server の端末一覧に 1 台が加わる。

HTML アプリの試験は、ページが背景色で伝える状態を、ウィンドウの画素から読み取って判定する。この部分は、ウィンドウマネージャーの `dwm`、画面を取り出す `xwd`、待ち受けに使う BusyBox の `nc` を必要とする。

Server への登録の試験は、一時ホームの下に試験専用のセッションバスと gnome-keyring を起動し、`secret-tool` が実際の Secret Service に保管することを確かめる。利用者のキーリングは使わない。このバスが要求に応じて起動するサービスは、キーリングがパスワードを尋ねるためのプログラム（`gcr` パッケージの gcr-prompter）だけである。gnome-keyring-daemon の起動コマンドは、デーモンが Secret Service の名前をバスに登録する前に戻る。試験は名前の持ち主が現れるのを待ってから、最初の保管を行う。QEMU のゲストには Secret Service がないので、同じ引数を受け取る代用のプログラムがファイルに保管する。

```sh
sudo apt install xvfb xauth xdotool libwebkitgtk-6.0-4 dwm x11-apps busybox-static bsdextrautils procps libsecret-tools gnome-keyring gcr dbus-daemon
cargo build --release --locked -p sanukite -p sanukite-server --bins
xvfb-run -a -s "-screen 0 1400x900x24 -nolisten tcp -noreset" sh scripts/linux-smoke.sh apps/linux/target/release target/release
```

空き容量の 2 つの試験は tmpfs をマウントするので、root で実行するか、パスワードなしで `sudo` を使える必要がある。どちらでもないときは、Vault の空き容量の手順を飛ばして理由を表示し、Server は空き容量の部分だけを省く。

Xvfb は最後のクライアントが切断すると画面を初期化する。`-noreset` はこれを止める。試験は途中でクライアントを終了して起動し直す。この指定がない Xvfb で、クライアントが画面を開けずに失敗したことが 1 回あった。Ubuntu 24.04 では、試験の前に上の [AppArmor のプロファイル](#ubuntu-2404-の-apparmor-プロファイル)をビルドしたディレクトリに対して入れる。

Windows から実行する場合は PowerShell 7.4 以上で次のコマンドを使う。事前に `scripts/linux-cross.ps1` で作った 4 本の ELF が `dist/linux-x64` に必要。

```powershell
pwsh -NoProfile -File scripts/linux-smoke.ps1 -Prepare
pwsh -NoProfile -File scripts/linux-smoke.ps1
```

初回のみ `-Prepare` で [QEMU の Windows 配布版](https://www.qemu.org/download/)、[7-Zip](https://github.com/ip7z/7zip/releases/tag/26.06)、Debian 12 のカーネルと [固定パッケージ](../scripts/linux-smoke.debs) を取得し、ハッシュを照合して `.tools` に展開する。既存キャッシュを含めてダウンロードは約 250 MB。配布元から固定版が消えた場合は、署名付き Debian InRelease に対応する Packages とインストーラの SHA256SUMS を確認し、対象とハッシュを一緒に更新する。

以降の実行はローカルだけで完結する。QEMU は TCG を使い、専用 initramfs にテスト対象と Debian の実行環境を収める。ゲストにはホストのドライブ、共有フォルダー、ネットワークアダプターを接続しない。仮想化設定の変更や管理者権限は不要。ゲストが `SANUKITE_SMOKE_OK` を返すと終了する。結果は `.tools/linux-vm/serial.log` に残る。

Windows ハイパーバイザー プラットフォームが有効な PC では `-Accel whpx` を付けられる。Core i7-14700F の PC で、デバッグビルドを使った全体の所要時間は、WHPX が 213 秒から 272 秒、TCG が 1,373 秒だった。TCG では、保存中のプロセスを 30 回終了させる手順だけで 880 秒かかった（WHPX では 56 秒）。この手順は、16 MB のノートを保存するプロセスを途中で終了させるたびに Vault を開き直し、版を読み直す。1 回の読み直しは、WHPX で 1.2 秒、TCG で 18 秒から 21 秒だった。スクリプトは、操作試験を WHPX では 600 秒、TCG では 2,700 秒で打ち切る。以前の上限の 300 秒は、TCG の所要時間より短かった。ゲストに CPU を 4 つ割り当てても、TCG の所要時間は 1,365 秒でほぼ変わらなかったので、操作試験の CPU は 1 つのままにしている。HTML アプリの部分は、WHPX のとき GTK の既定のレンダラーで描画し、TCG のとき Cairo で描画する。TCG では GL をソフトウェアで処理するので、既定のレンダラーでは描画に数分かかる。

パレットを日本語で絞り込む 3 か所では、パレットが開いてから 1 秒待って入力を始める。xdotool は、キーボード配列にない文字を、空いているキーに 1 文字ずつ割り当てて送る。WHPX のゲストでは、パレットが開いた直後に「承認」を打つと、1 文字目が絞り込み欄に入らないことがあった。12 回のうち 3 回で、「認」だけの絞り込みで先頭に来る「提案を確認」が実行された。1 秒待ってから打った 12 回は、すべて「承認の取り消し」を実行した。待ち時間を入れる前は、全体を通した 8 回の実行のうち 5 回がこの手順で止まった。Wayland のための修正（[下の 5](#日本語入力と-wayland-の試験)）を入れていないクライアントでも、4 回のうち 1 回止まった。待ち時間を入れた後の 2 回は最後まで通った。

`-Ubuntu` を付けると、同じ試験を [Ubuntu 24.04 のパッケージで作るゲスト](#ubuntu-2404-のパッケージでゲストを作る)で実行する。

ゲストは起動直後に、initramfs をバインドマウントして「/」に移し、そこへ入り直す。bubblewrap は initramfs の上では pivot_root ができず、単純な chroot の中ではユーザー名前空間を作れない。この入り直しで、外部拡張と WebKitGTK の隔離がゲストの中でも実機と同じように働く。

### 日本語入力と Wayland の試験

[もう 1 つの試験](../scripts/linux-session.sh)は、入力メソッド、Wayland のコンポジター、読み上げソフト用のバスのどれかが要る操作を扱う。第 2 引数で内容を選ぶ。どれも一時ホームと試験専用のセッションバスを使う。表の上の 5 つは CI の Ubuntu 24.04 で実行する。12 個とも [Windows の PC のゲスト](#windows-の-pc-のゲストで実行する)で実行できる。IBus を使う 5 つ（`ibus`、`ibus-wayland`、`ibus-switch`、`ibus-candidates`、`ibus-gnome`）と `names` を実行できるゲストは、[Ubuntu 24.04 のパッケージで作るもの](#ubuntu-2404-のパッケージでゲストを作る)だけである。

| 引数 | 環境 | 確かめる内容 |
| --- | --- | --- |
| `ibus` | Xvfb、IBus、Mozc | かなのまま確定した「にほんご」と、変換して確定した「日本語」が 1 回ずつノートに入り、Ctrl+S で保存される。パレットの絞り込み欄で「や」を確定してもパレットは開いたままで、次の Enter で「名前や場所を変更」が実行される。改名の欄に「日本語」を入力すると、ファイルが `日本語.md` になる。入力メソッドが有効なまま、Escape でパレットが閉じる。最後に、Mozc が受け取る半角/全角キーで入力メソッドを切って英字の 1 行を入力し、同じキーで戻して、かなの 1 行を入力する |
| `fcitx` | Xvfb、Fcitx 5、Mozc | `ibus` と同じ操作。入力メソッドのオンとオフには、Fcitx の既定の Ctrl+Space を使い、切り替わったことを `fcitx5-remote` で確かめる |
| `wayland` | 画面のない sway、GTK の Wayland バックエンド | 入力と Ctrl+S での保存。ほかのプログラムがコピーした文字列の貼り付け。全選択してコピーした本文を、ほかのプログラムが受け取れること |
| `fcitx-wayland` | 画面のない sway、Fcitx 5、Mozc、GTK の Wayland バックエンド | `fcitx` と同じ操作。GTK には `GTK_IM_MODULE=wayland` を指定する。GTK は Fcitx のモジュールを使わず、Wayland のテキスト入力のプロトコル（text-input-v3）で、sway を介して Fcitx とやり取りする。確定した文字がこのプロトコルで届いたことを、クライアントの通信の記録で確かめる。この環境にはポインターを動かす道具がないので、改名のダイアログは Tab と Enter で確定する |
| `fcitx-wayland-start` | `fcitx-wayland` と同じ | クライアントを 20 回起動して、毎回の通信の記録を調べる。テキスト入力を求める要求（`get_text_input`）が、ウィンドウの最初の大きさに応える要求（`ack_configure`）より前にあり、sway がそのテキスト入力にフォーカスを知らせていること（`enter`）を確かめる |
| `ibus-wayland` | 画面のない sway、IBus、Mozc、GTK の Wayland バックエンド | `ibus` と同じ操作。GTK には `GTK_IM_MODULE=ibus` を指定する。GTK は IBus のモジュールを使い、sway を介さずに、IBus のバスで IBus とやり取りする。確定した文字がこのバスで届いたこと（`CommitText`）を、バスの通信の記録で確かめる |
| `fcitx-switch` | Xvfb、Fcitx 5、Mozc | Fcitx に、英語（US）のキーボード、Mozc、ドイツ語のキーボードの 3 つを登録する。Ctrl を押したまま Space を繰り返し押して順に切り替え、切り替わった先を `fcitx5-remote` で確かめる。Mozc でかなと漢字を、2 つのキーボードで同じ 2 つのキーを入力すると、ドイツ語では「zy」、英語では「yz」がノートに入る。続けて、かなを変換している途中で入力メソッドをオフにして 2 つのキーを入力し、その後に Mozc へ戻して、もう一度かなを確定する。キーがノートに入って保存でき、前に確定した文字が重ねて入らないことを確かめる |
| `ibus-switch` | Xvfb、IBus、Mozc | Mozc と英語（US）のキーボードのエンジンを、`ibus engine` コマンドで切り替える。それぞれで 1 行を入力し、`fcitx-switch` と同じように、変換の途中での切り替えと、戻した後の入力を確かめる |
| `fcitx-candidates` | Xvfb、Fcitx 5、Mozc | クライアントが Fcitx に知らせる入力位置と、Fcitx が変換候補を並べるウィンドウの位置。1 行目の 2 文字目の後ろにキャレットを置いて、知らされた位置を読む。キャレットを文末に移してからその位置をクリックし、入力メソッドをオフにして打った 1 文字が、2 文字目の後ろに入ることを確かめる。次に、空の行でかなを変換して候補の一覧を出す。知らされた位置が、変換を始める前のキャレットの位置と同じで、候補のウィンドウの左上が、その位置の左端で行のすぐ下にあることを確かめる。パレットの絞り込み欄でも候補を出し、知らされた位置がパレットのウィンドウの中にあり、候補のウィンドウがそのすぐ下に出ることを確かめる。Escape を 2 回押すと変換が取り消されて候補のウィンドウが消え、ノートには何も入らない |
| `ibus-candidates` | Xvfb、IBus、Mozc | `fcitx-candidates` と同じ手順を IBus で行う。IBus の下では、変換候補のウィンドウを Mozc のプログラム（mozc_renderer）が描く。クライアントが IBus に知らせる入力位置を読み、その位置をクリックすると、キャレットが同じ文字の境目に入ることを確かめる。候補のウィンドウは、上端が行のすぐ下にあり、知らされた位置がウィンドウの左端から右端までの間にあることを確かめる |
| `ibus-gnome` | 画面のない GNOME Shell、IBus、Mozc、GTK の Wayland バックエンド | `ibus` と同じ操作を、sway の代わりに [GNOME Shell を画面なしで起動して](#gnome-shell-の上で試す)行う。IBus は GNOME Shell が起動する。GTK には入力メソッドのモジュールを指定せず、確定した文字が Wayland のテキスト入力のプロトコルで届いたことを確かめる。入力メソッドのオンとオフには、トップバーのメニューで入力ソースを選ぶときと同じ処理を使う。続けて、GNOME Shell が描く変換候補の一覧を、ノートとパレットの絞り込み欄で出す。GNOME Shell の持つキャレットの位置が、クライアントの知らせた位置にウィンドウの位置を足したものと一致し、一覧がその行のすぐ下から始まることを確かめる。最後に Super+Space を押し、入力ソースとノートがどうなったかを出力する。この結果は合否に使わない |
| `names` | Xvfb、AT-SPI のバス（at-spi2-core） | 画面の部品が[読み上げソフトに渡す名前](#読み上げソフトに渡す名前)。16 の画面を順に開き、表示中の部品を AT-SPI で読む。ボタン、入力欄、選択欄、一覧とその行、キーボードで移れる部品のうち、名前がないものと、名前が記号だけのものがあれば失敗にする |

```sh
sudo apt install dbus-daemon procps xvfb xauth xdotool dwm ibus ibus-gtk4 ibus-mozc fcitx5 fcitx5-modules fcitx5-frontend-gtk4 fcitx5-mozc sway wtype wl-clipboard
xvfb-run -a -s "-screen 0 1400x900x24 -nolisten tcp -noreset" sh scripts/linux-session.sh apps/linux/target/release ibus
xvfb-run -a -s "-screen 0 1400x900x24 -nolisten tcp -noreset" sh scripts/linux-session.sh apps/linux/target/release fcitx
sh scripts/linux-session.sh apps/linux/target/release wayland
sh scripts/linux-session.sh apps/linux/target/release fcitx-wayland
sh scripts/linux-session.sh apps/linux/target/release fcitx-wayland-start
sh scripts/linux-session.sh apps/linux/target/release ibus-wayland
xvfb-run -a -s "-screen 0 1400x900x24 -nolisten tcp -noreset" sh scripts/linux-session.sh apps/linux/target/release fcitx-switch
xvfb-run -a -s "-screen 0 1400x900x24 -nolisten tcp -noreset" sh scripts/linux-session.sh apps/linux/target/release ibus-switch
xvfb-run -a -s "-screen 0 1400x900x24 -nolisten tcp -noreset" sh scripts/linux-session.sh apps/linux/target/release fcitx-candidates
xvfb-run -a -s "-screen 0 1400x900x24 -nolisten tcp -noreset" sh scripts/linux-session.sh apps/linux/target/release ibus-candidates
sh scripts/linux-session.sh apps/linux/target/release ibus-gnome
xvfb-run -a -s "-screen 0 1400x900x24 -nolisten tcp -noreset" sh scripts/linux-session.sh apps/linux/target/release names
```

`ibus-gnome` には、上のパッケージのほかに gnome-shell が要る。`names` には at-spi2-core と `gdbus` が要る。

CI のランナーには IBus 1.5.29、Fcitx 5.1.7、Mozc 2.28.4715.102、sway 1.9、GTK 4.14.5 が入る。`fcitx-wayland-start` を除く 4 つは、[コミット c869056 の実行](https://github.com/hckaye/sanukite/actions/runs/51040986038)でも通った。次の[実行](https://github.com/hckaye/sanukite/actions/runs/51044110079)で `fcitx-wayland` が失敗し、下の 5 の修正を入れた。この修正、`fcitx-wayland-start`、ゲストに合わせて直した手順は、まずランナーと同じ版のパッケージで作った[ゲスト](#ubuntu-2404-のパッケージでゲストを作る)で、5 つとも通ることを確かめた。その後、[コミット 3ecb332 の実行](https://github.com/hckaye/sanukite/actions/runs/51334890153)で、5 つともランナーで通った。`fcitx-wayland-start` は、20 回の起動のどれでも、クライアントがウィンドウの最初の大きさに応えるより前にテキスト入力を求め、そのテキスト入力に sway からフォーカスの通知（`enter`）が届いたと報告した。

`ibus-wayland`、`fcitx-switch`、`ibus-switch`、`fcitx-candidates` の 4 つは後から加えた。CI のワークフローには入れておらず、Core i7-14700F の PC の[ゲスト](#windows-の-pc-のゲストで実行する)だけで実行した。Ubuntu 24.04 のパッケージで作るゲストでは 4 つとも、Debian 12 のゲストでは Fcitx を使う 2 つが、3 回続けて通った。この 4 つを加えるときに、スクリプトの共通の手順を関数にまとめ直した。その後に `ibus-gnome` を加えた。これも CI のワークフローには入れておらず、同じ PC の Ubuntu 24.04 のパッケージで作るゲストで 3 回続けて通った。`ibus-gnome` を加えた後のスクリプトでは、Ubuntu のパッケージのゲストで 10 個とも、Debian 12 のゲストで IBus を使わない 6 つが通った。その後に `ibus-candidates` を加え、`fcitx-candidates` の手順を Fcitx と IBus の両方で使う形にまとめ直した。`ibus-candidates` も、同じ PC の Ubuntu 24.04 のパッケージで作るゲストで 3 回続けて通った。まとめ直した後のスクリプトでは、Ubuntu のパッケージのゲストで 11 個とも、Debian 12 のゲストで IBus を使わない 6 つが通った。後から加えた 6 つは、ランナーでは実行していない。最後に加えた `names` も、同じ PC の Ubuntu 24.04 のパッケージで作るゲストだけで実行した。

#### 読み上げソフトに渡す名前

Orca などの読み上げソフトは、AT-SPI という仕組みで画面の部品の種類と名前を受け取る。`names` は、同じ仕組みでクライアントに尋ねて、名前を判定する。

```powershell
pwsh -NoProfile -File scripts/linux-smoke.ps1 -Prepare -Ubuntu -Accel whpx -Session names
```

`-Prepare` は、278 個のパッケージに加えて [at-spi2-core](../scripts/linux-ubuntu-names.debs) を取得する。開く画面は、ウィンドウの編集・閲覧・AI エージェントの 3 つの状態、コマンド、同期先の一覧、Sanukite Server と 3 つの同期先（Dropbox、GitHub、Google Drive）の入力欄、過去の版の一覧と内容、改名、提案、HTML アプリの一覧、HTML アプリの表示とソースである。同期先は入力欄を開くだけで、接続しない。

この試験を加える前のクライアントは失敗した。記号だけのボタン、入力欄、一覧とその行の多くに名前がなかった。加えた後のクライアントは、Core i7-14700F の PC の WHPX で 4 回実行してすべて通り、112 秒から 136 秒かかった。

HTML アプリのページは、WebKitGTK の別のプロセスが読み上げソフトに渡す。GTK 4.14.5 では、ページを開いた後も、ページの内容がウィンドウの部品の一覧につながらなかった。GTK は、ウェブの表示欄を読み上げ用に準備し終えた後に届いたページだけをつなぐ。クライアントはページを読み込む前にこの準備を済ませるようにした。試験は、ページの題名とページの中のボタンが、ウィンドウの一覧に現れることを確かめる。

確かめたのは、部品が渡す名前と、キーボードで移れるかどうかである。Orca での実際の読み上げ、読む順序、実機での動作は確かめていない。Debian 12 のゲストには `gdbus` がなく、GTK 4.8 での名前は調べていない。ページをウィンドウの一覧につなぐ GTK の機能は 4.14 で加わったので、GTK 4.8 では HTML アプリの内容がこの一覧に現れない。

Fcitx 5.1.7 の既定の設定には、次の入力メソッドへ移るキーがない（`EnumerateForwardKeys` が空）。Ctrl+Space は入力メソッドのオンとオフを切り替え、Ctrl を押したまま Space を押し続けると、押すたびに次の入力メソッドへ移る。`fcitx-switch` はこの操作で 3 つを一巡する。最初に書いた手順は Ctrl と左 Shift を押していて、入力メソッドが替わらずに止まった。直したのは試験の手順で、クライアントは直していない。

変換の途中で入力メソッドをオフにすると、Fcitx では変換中のかなが消えた（5.0.21 と 5.1.7）。5.1.7 の通信の記録では、Fcitx はオフにするキーへの応答で空の変換中文字列を送り、確定する文字は送っていない。IBus 1.5.29 では、エンジンを替えると変換中のかなが確定されてノートに入った。どちらでも、その後に打ったキーはノートに入り、保存でき、Mozc に戻すと続けて入力できた。試験は、かなが残る場合と消える場合の両方を受け入れる。

`fcitx-candidates` では、クライアントが Fcitx に知らせる入力位置（`SetCursorRect`）は画面の左上から数えた座標で、その位置をクリックすると、位置を読んだときと同じ文字の境目にキャレットが入った。Fcitx は、候補のウィンドウの左上を、知らされた位置の左端で行のすぐ下に置いた（5.0.21 と 5.1.7）。

`ibus-candidates` では、クライアントが IBus に知らせる入力位置（`SetCursorLocation`）も画面の左上から数えた座標で、その位置をクリックすると、位置を読んだときと同じ文字の境目にキャレットが入った。候補のウィンドウを描いたのは Mozc の mozc_renderer で、上端は行のすぐ下、左端は知らされた位置より 27 画素左だった。この 27 画素は、ノート、日本語のフォントを足したゲストのノート、パレットの絞り込み欄のどれでも同じだった。[画像](#画面の画像を保存する)では、ウィンドウの左の列に候補の番号が並び、候補の文字が変換中の文字列の左端にそろっている。試験は、ほかの IBus の試験と同じく、IBus をパネルなしで起動する。パネル（ibus-ui-gtk3）を付けて起動すると、このゲストでは GTK 3 がアイコンの画像を読み込めず、パネルは起動の直後に終了した。そのときも、候補を描いたのは mozc_renderer だった。

確かめていない範囲は次のとおり。

- 入力メソッドは、Mozc が最初から有効になる設定を一時ホームに書いて起動する。切り替えは、Fcitx の既定のキーと、IBus のコマンドで確かめた。IBus のキーでの切り替えは確かめていない。試験は IBus をパネルなし（`--panel=disable`）で起動する。ゲストには `setxkbmap` がなく、IBus はこのコマンドを実行できなかったと記録するので、キーボード配列の違うエンジンも試していない。
- ランナーと、`-Pictures` を付けないゲストには、日本語のフォントがない。文字と候補のウィンドウの見え方は、フォントを足したゲストの[画面の画像](#画面の画像を保存する)を目で見て確かめただけで、試験は判定しない。
- 候補の位置は、Xvfb の上の Fcitx 5 のウィンドウ、Xvfb の上の IBus で Mozc が描くウィンドウ、GNOME Shell が描く一覧で確かめた。sway の上の候補と、IBus のパネルが動いているときの候補は確かめていない。
- Wayland 上の日本語入力は、sway の上で、Fcitx 5 と Wayland のテキスト入力のプロトコルの組み合わせ、IBus と GTK の IBus のモジュールの組み合わせを確かめた。GNOME は、画面のない GNOME Shell 46 の上で、IBus と Wayland のテキスト入力のプロトコルの組み合わせを確かめた。systemd や gnome-session のある実際の GNOME のセッション、実物のキーボード、KDE のセッションは確かめていない。

この試験を通すまでに、クライアントを 5 か所直した。

1. **入力メソッドにキーが届かなかった。** GTK がテキスト欄のフォーカスを入力メソッドに知らせるのは、編集できる欄にフォーカスが入ったときと、アクティブなウィンドウでフォーカスを持つ欄が編集可能に変わったときに限られる（GTK 4.14.5 の `gtktextview.c`）。クライアントはノートを読み込むあいだ編集欄を読み取り専用にする。ウィンドウがアクティブになる前に読み取り専用のままフォーカスを受けた編集欄は、どちらの通知も受けなかった。IBus はフォーカスを知らされていない欄のキーを処理しないので、打ったローマ字がそのままノートに入った。アクティブでないウィンドウの編集欄を編集可能に戻すときは、フォーカスを一度外して入れ直すようにした。
2. **確定した後に保存できなかった。** クライアントは、変換中は自動保存とコマンドを止める。IBus 1.5.29 のクライアントライブラリは、キーの処理中にエンジンが送る「変換中の表示を消す」通知を受け取らずに捨て、警告 `Type 'h' is not supported.` を出す。このため確定の後も変換中の扱いが続き、Ctrl+S が効かなかった。確定の文字が入った後、入力メソッドからの報告がないまま自動保存の待ち時間（320 ミリ秒）が過ぎれば、変換は終わったものとして扱う。
3. **変換して確定した文字が 2 回入った。** 同じ通知が捨てられるので、IBus のライブラリの中では確定済みの文字が変換中の表示として残る。ライブラリは、フォーカスが欄を離れるときにその表示をもう一度確定する。試験では、最初の保存の時点で 1 回だった「日本語」が、パレットと改名の操作の後には「日本語日本語」になっていて、改名したファイルも `日本語日本語.md` になった。IBus には GTK 4 のキーを処理する方法が 3 つあり、環境変数 `IBUS_ENABLE_SYNC_MODE` で選べる。1.5.29 の既定は 1 で、上の通知を捨てる。1.5.27 と 1.5.28 が既定にしていた 2 では通知が届き、試験の全手順が通った。0 では、確定に続けて押した改行の Enter がノートに入らなかった。1.5.30 以降で調べた 4 つの版（1.5.30、1.5.31、1.5.32、1.5.35）は、1 のままでこの通知を処理する。そこでクライアントは、`ibus version` が 1.5.29 か 1.5.29-rc2 を返し、利用者がこの変数を設定していないときに限り、自分のプロセスの中で 2 を選ぶ。Ubuntu 24.04 のパッケージは 1.5.29-rc2 と表示し、このタグは 1.5.29 と同じコミットを指す。変数は IBus のモジュールが読んだ直後に消すので、クライアントが起動するブラウザーや AI の CLI には渡らない。利用者が変数を設定していれば、その値をそのまま使う。
4. **パレットが Escape で閉じなかった。** 一覧から選ぶダイアログの絞り込み欄（GtkSearchEntry）は、Escape を自分で受け取り、ダイアログに渡さない。欄が Escape を受けたときにダイアログを閉じるようにした。入力メソッドとは関係がなく、Debian 12 のゲストでも再現したので、[GTK の操作試験](#自動試験)に手順を加えた。
5. **Wayland で、ノートの欄が入力メソッドに知らされない起動があった。** CI の[実行](https://github.com/hckaye/sanukite/actions/runs/51044110079)で、`fcitx-wayland` が Mozc の選択を待って時間切れになった。Fcitx はフォーカスのある欄の入力メソッドを返さず、クライアントと sway の通信の記録には、テキスト入力を求める要求（`get_text_input`）だけがあり、sway からのフォーカスの通知（`enter`）がなかった。GTK は、入力コンテキストが入力メソッドに最初に何かを伝えるときに、テキスト入力を sway に求める（GTK 4.14.5 と 4.8.3 の `gtkimcontextwayland.c`）。sway 1.9 は、ウィンドウがキーボードのフォーカスを得るときに、その時点で存在するテキスト入力へ `enter` を送る（`text_input.c`）。入力メソッドが後から接続したときにも送る。フォーカスの後に作られたテキスト入力には送らない。この失敗は、CPU を 4 つ割り当てたゲストで再現した。直す前のクライアントを 40 回起動すると、Ubuntu 24.04 のパッケージのゲストでは、デバッグビルドで 10 回、リリースビルドで 16 回と 14 回、`enter` が届かなかった。Debian 12 のゲストでは、デバッグビルドで 3 回届かなかった。CPU が 1 つのときは、Ubuntu のパッケージのゲストで、WHPX でも TCG でも 40 回とも届いた。

   通信の記録では、クライアントはどの起動でも、ウィンドウの最初の大きさに応えた直後に、コンポジターが提供するインターフェースの一覧を求めていた（`get_registry`）。`get_text_input` を送るのは、その一覧を受け取って処理した後である。`enter` が届いた起動では、一覧の処理が先にあり、`get_text_input` は、最初のフレームを送る要求（`wl_surface` の `attach` と `commit`）の 15 ミリ秒前にあった。届かなかった起動では、最初のフレームを先に送っていて、`get_text_input` はその 0.2 ミリ秒後にあった。キーボードのフォーカスの通知（`wl_keyboard` の `enter`）は、どちらの起動でも、最初のフレームを送ってから 2 ミリ秒以内に届いた。sway がフォーカスを与えた時点で、届かなかった起動にはテキスト入力がまだなかったことになる。時刻を読んだのは、リリースビルドのそれぞれ 1 回の起動である。デバッグビルドの 40 回では、`get_text_input` のある行は、`enter` が届いた起動ではどれも同じで、届かなかった起動ではどれもその 15 行後ろだった。

   直した後のクライアントは、ウィンドウを作る前にテキスト入力を求める。CPU が 4 つのゲストで、デバッグビルドを Ubuntu のパッケージでは 40 回、Debian では 80 回起動し、どの回も要求がウィンドウの最初の大きさに応えるより前にあり、`enter` が届いた。Wayland 以外の画面では、この処理は何もしない。


Fcitx 5 の試験は、1 から 4 を直した後のクライアントで実行し、最初から全手順が通った。直す前のクライアントでは実行していない。後から加えた Wayland 上の Fcitx 5 の試験と、入力メソッドをオフにしてから戻す手順も、最初の実行で通った。

#### Windows の PC のゲストで実行する

`scripts/linux-smoke.ps1` に `-Session` を付けると、[GTK の操作試験](#自動試験)の代わりに、この試験の 1 つを同じ Debian 12 のゲストで実行する。値は `fcitx`、`wayland`、`fcitx-wayland`、`fcitx-wayland-start`、`fcitx-switch`、`fcitx-candidates` のどれかにする。

```powershell
pwsh -NoProfile -File scripts/linux-smoke.ps1 -Prepare
pwsh -NoProfile -File scripts/linux-smoke.ps1 -Accel whpx -Session fcitx-wayland
```

`-Prepare` は、sway、Fcitx 5、Mozc とその依存の [40 個のパッケージ](../scripts/linux-session.debs)（合計 23.3 MiB）も取得する。一覧は Debian 12.15 の Packages から作った。Packages の SHA-256 が InRelease の値と一致することと、InRelease の署名を確かめてある。ゲストに入る版は sway 1.7、wlroots 0.15.1、Fcitx 5.0.21、Mozc 2.28.4715.102、GTK 4.8.3、wtype 0.4 である。sway は root での起動を断るので、ゲストは試験用のユーザーを作り、その権限で試験を実行する。合格すると `SANUKITE_SESSION_OK` を返す。この試験のゲストには CPU を 4 つ割り当てる。上の 5 の失敗が、CPU が 1 つのゲストでは起きなかったからである。Core i7-14700F の PC で WHPX を使うと、1 つの試験は 14 秒から 57 秒で終わった。TCG でも 19 秒から 55 秒だった。

Debian 12 のゲストでは、IBus を使う 5 つの試験を実行できない。Debian 12 の IBus は 1.5.27 で、上の 2 と 3 が起きた 1.5.29 と版が違うので、Debian のパッケージの一覧には IBus を入れていない。この 5 つは [Ubuntu 24.04 のパッケージで作るゲスト](#ubuntu-2404-のパッケージでゲストを作る)で実行する。

Debian 12 のゲストの版に合わせて、試験の手順を 3 か所直した。直した手順は、Debian 12 のゲスト、Ubuntu 24.04 のパッケージで作るゲスト、CI のランナーで通った。

- sway 1.7 では、wtype を呼ぶたびに、クライアントのウィンドウがキーボードのフォーカスを失ってから得直した。通信の記録では、呼び出しごとに `wl_keyboard` の `keymap`、`leave`、`enter` が届き、GTK がテキスト入力を無効にしてから有効にし直していた。変換中の文字はここで消える。ローマ字の入力から確定のキーまでを、1 回の wtype で送るようにした。CI の sway 1.9 では、キーごとに wtype を呼ぶ手順が通っていた。
- 改名のダイアログを Enter で確定した後、sway 1.7 が wlroots の中で異常終了した。sway のログでは、最後の wtype の仮想キーボードが取り除かれた直後に、ダイアログが閉じていた。確定のキーを送る wtype が、ダイアログが閉じた後まで 3 秒残るようにした。
- Fcitx 5.0.21 の `fcitx5-remote` には、Fcitx が応答するかを調べる `--check` がない。引数なしの呼び出しは Fcitx が応答するまで失敗するので、`--check` が失敗したときはこちらで確かめる。

#### Ubuntu 24.04 のパッケージでゲストを作る

`-Ubuntu` を付けると、ゲストに入れるプログラムとライブラリが、Debian 12 のものから Ubuntu 24.04 のものに替わる。CI のランナーと同じ版の GTK、sway、Fcitx、IBus で、[GTK の操作試験](#自動試験)と 12 個の試験を手元で実行できる。`-CrossSync` とは併用できない。

```powershell
pwsh -NoProfile -File scripts/linux-smoke.ps1 -Prepare -Ubuntu -Accel whpx
pwsh -NoProfile -File scripts/linux-smoke.ps1 -Accel whpx -Ubuntu -Session ibus
```

1 行目は、[278 個のパッケージ](../scripts/linux-ubuntu.debs)（合計 168.1 MiB）を `archive.ubuntu.com` から取得し、SHA-256 を照合して `.tools/linux-ubuntu` に展開してから、操作試験を実行する。一覧は、2026 年 12 月 22 日の noble、noble-updates、noble-security の Packages（main と universe）から、依存をたどって作った。Packages の SHA-256 が InRelease の値と一致することと、InRelease の署名を確かめてある。署名した鍵の指紋は F6ECB3762474EDA9D21B7022871920D1991BC93C で、[Ubuntu の Wiki](https://wiki.ubuntu.com/SecurityTeam/FAQ) に載っている 2018 年のアーカイブの鍵と一致した。

`archive.ubuntu.com` には、新しい版に置き換わった noble-updates の版が残っていなかった。2026 年 12 月 23 日に、libc6 の 2.39-0ubuntu8.12、8.6、8.1 と libgtk-4-1 の 4.14.5+ds-0ubuntu0.9、0ubuntu0.1 を求めると、5 つとも 404 が返り、Launchpad の `https://launchpad.net/ubuntu/+archive/primary/+files/` からは 5 つとも取得できた。一覧の 278 個のうち 133 個は noble-updates の版なので、更新が出たものから同じように取得できなくなると考えられる。そこで、`archive.ubuntu.com` から取得できなかったパッケージは、Launchpad からファイル名で取得する。どちらから取得しても、一覧の SHA-256 と照合する。取得先の `archive.ubuntu.com` をわざと存在しない場所に替えて試すと、278 個がすべて Launchpad から届き、SHA-256 も一致した。

ゲストに入る版は、GTK 4.14.5、GtkSourceView 5.12.0、WebKitGTK 2.52.6、sway 1.9、wlroots 0.17.1、Fcitx 5.1.7、IBus 1.5.29（`ibus version` の表示は 1.5.29-rc2）、Mozc 2.28.4715.102、wtype 0.4、glibc 2.39 である。このゲストは、次の点でランナーと違う。

- カーネルは Debian 12 の 6.1.0-50 のままである。
- クライアントは、Windows の PC で Debian 12 のライブラリに対してクロスビルドしたものである。ランナーは Ubuntu 24.04 の上でビルドする。
- 操作試験は root で動き、資格情報は GNOME Keyring の代わりに、ファイルへ保存する代用のプログラムが受け取る。12 個の試験は専用のユーザーで動く。
- 試験が使わないパッケージを一覧から外した。Python、Perl、systemd、アイコンテーマ、GStreamer のプラグインなどである。

Core i7-14700F の PC で WHPX を使うと、デバッグビルドの操作試験は 271 秒、5 つの試験はそれぞれ 22 秒から 57 秒で通った。CI と同じリリースビルドでは、操作試験が 212 秒、5 つの試験が 21 秒から 56 秒で通った。TCG では、デバッグビルドの操作試験が 1,267 秒、5 つの試験が 18 秒から 56 秒で通った。試験を 9 つにして[表示を 2 か所直した](#画面の画像を保存する)後のデバッグビルドでは、WHPX で、操作試験が 270 秒、9 つの試験が 24 秒から 61 秒で通った。Debian 12 のゲストでは、操作試験が 267 秒、6 つの試験が 20 秒から 57 秒で通った。`ibus-gnome` を加えた後は、Ubuntu のパッケージのゲストで、操作試験が 270 秒、10 個の試験が 23 秒から 76 秒で通った。いちばん長い 76 秒は `ibus-gnome` である。Debian 12 のゲストでは、操作試験が 271 秒、6 つの試験が 21 秒から 57 秒で通った。`ibus-candidates` を加えた後は、Ubuntu のパッケージのゲストで 11 個の試験が 15 秒から 68 秒、Debian 12 のゲストで 6 つの試験が 17 秒から 52 秒で通った。操作試験は、このときは実行していない。

#### GNOME Shell の上で試す

`-Ubuntu -Session ibus-gnome` は、Ubuntu 24.04 の標準のデスクトップが使う GNOME Shell を、画面なしでゲストに起動して `ibus-gnome` を実行する。

```powershell
pwsh -NoProfile -File scripts/linux-smoke.ps1 -Prepare -Ubuntu -Accel whpx -Session ibus-gnome
```

`-Prepare` は、GNOME Shell とそれが読み込むライブラリの [119 個のパッケージ](../scripts/linux-ubuntu-gnome.debs)（合計 24.2 MiB）を追加で取得する。一覧は、2026 年 12 月 24 日の noble と noble-updates の Packages から、gnome-shell の依存をたどって作った。Packages の SHA-256 が InRelease の値と一致することと、InRelease の署名を、上と同じ鍵で確かめてある。壁紙、Python、systemd、PipeWire のデーモンなど、試験が使わないパッケージは外した。ゲストに入る版は GNOME Shell 46.0（パッケージは 46.0-0ubuntu6~24.04.18）、Mutter 46.2、GJS 1.80.2 である。この 119 個は、ほかの試験のゲストには入れない。

このゲストは、次の点で実際の GNOME のセッションと違う。

- systemd、logind、gnome-session、gnome-settings-daemon、NetworkManager がない。GNOME Shell は、システムバスに接続できないと起動の途中で終了した。試験は、サービスが 1 つもないシステムバスを自分で用意する。
- モニターは 1400×900 の仮想のもの 1 つで、GPU はない。実物のキーボードもない。試験は GNOME Shell の中に仮想のキーボードを作ってキーを送る。GNOME Shell が画面に出すキーボードと同じ仕組みで、キーは GNOME Shell の入力メソッドの処理を通ってからウィンドウに届く。
- 試験は、GNOME Shell に JavaScript を実行させる D-Bus のメソッド（`org.gnome.Shell.Eval`）で、キーを送り、ウィンドウの題名と候補の一覧の位置を読む。このメソッドは、`--unsafe-mode` で起動した GNOME Shell だけが受け付ける。
- IBus は GNOME Shell が起動する（`ibus-daemon --panel disable`）。GNOME Shell のソースでは、systemd に IBus のユニットがないときの起動である。入力ソースは、GSettings のキーファイルに Mozc と英語（US）のキーボードを書いて与える。

クライアントは、この試験のために直した箇所がない。この試験で、クライアントの外の動作が 3 つ分かった。

**Super+Space で入力ソースが替わらなかった。** Mozc がかなを受け付けている状態で、ノートにフォーカスがあるときに Super+Space を押すと、入力ソースは Mozc のままで、ノートに全角の空白が入った。IBus の通信の記録では、GNOME Shell は Space のキーを Mod4（Super）の修飾つきで IBus に渡し、Mozc は処理したと答えていた。上流の Mutter 46.2 のソース（`src/core/events.c`）は、キーを自分のショートカットと照合するより前に、テキスト入力を使うウィンドウの入力メソッドへ渡す。ゲストの Mozc と同じ版（2.28.4715.102）の IBus エンジンのソース（Debian 12 のパッケージの `src/unix/ibus/key_translator.cc`）が読む修飾キーは Shift、Control、Alt、Caps Lock で、Super は読まない。Fedora の不具合報告には、Super+Space で Mozc から英語の入力に戻れないという題のもの（[2257171](https://bugzilla.redhat.com/show_bug.cgi?id=2257171)）と、Super+Space が一部の入力メソッドで働かないという題のもの（[2259218](https://bugzilla.redhat.com/show_bug.cgi?id=2259218)）がある。クライアントの側には直す箇所がないので、試験は入力ソースをメニューと同じ処理で切り替え、Super+Space の結果は出力するだけにした。実機の Ubuntu 24.04 で同じことが起こるかは確かめていない。

**候補の一覧の横の位置が、変換の 1 つ前の状態の位置になることがあった。** クライアントの通信の記録では、変換中の文字列が変わるたびに、GTK がキャレットの位置を GNOME Shell に送っていた。送られた位置は、どれも、文字列が変わる前のキャレットの位置だった。かなを打ち終えたときのキャレットは文字列の右端にあり、変換を始めると左端へ移るが、GNOME Shell に届く位置は、次に文字列が変わるまで右端のままである。候補の一覧は、文字列の右端の下に出てそのまま動かなかった実行と、左端の下に出た実行があった。縦の位置は、どの実行でも行のすぐ下だった。右端の下に出た実行で、一覧にレイアウトをもう一度求めると、一覧は左端のキャレットの下へ移った。GNOME Shell 46.0 のソース（`js/ui/ibusCandidatePopup.js` と `js/ui/boxpointer.js`）では、新しい位置が届くと、位置を表す目印を動かしてから一覧のレイアウトを求め、一覧はレイアウトのときに目印の配置を読む。ゲストの GTK と同じ版（4.14.5）のソース（`gtk/gtkimcontextwayland.c`）では、キャレットの位置を受け取る関数は値を保存するだけで、コンポジターへ送る処理は、入力メソッドからの変更を反映した直後などにだけ呼ばれる。2026 年 12 月 25 日の GTK の main ブランチでは、同じ関数が次のレイアウトの処理を要求し、レイアウトのあとで、位置が変わっていればコンポジターへ送る。GtkTextView は、自分の入力コンテキストをアプリケーションに渡す関数を持たないので、クライアントでは直していない。試験は、一覧の左端が、その文字列の変換中にクライアントが知らせた位置のどれかにあることを確かめる。

**起動の途中で入力デバイスが増えると、GNOME Shell が何も描かなくなった。** 試験が仮想のキーボードを作るのが、GNOME Shell が起動を終える前だった実行のうち 2 回で、GNOME Shell は 1 フレームも描かず、起動の処理が終わらなかった。この状態は、起動を終えた GNOME Shell でも作れた。ステージを非表示にしてから仮想のデバイスを 1 つ作ると、ステージを表示し直して再描画を求めても、フレームは描かれなかった。デバイスを作らずに同じことをすると描かれた。描かなくなったステージでタイムラインを 1 つ始めるとフレームが描かれ、その後は再描画の求めにも応じた。上流の Mutter 46.2 に入っている Clutter のソース（`clutter/clutter/clutter-stage.c`）では、ステージは、イベントが待ち行列にあって、更新を予約済みとする印が立っているあいだ、フレームを予約しない。この印は 1 フレームを最後まで処理したときに消え、ステージが表示されていないあいだに来たフレームでは消えない（`clutter-stage-view.c`）。試験は、GNOME Shell が起動を終えたと答えるまで、仮想のキーボードを作らない順序にした。この順序にしてから、起動までを 20 回くり返し、20 回とも GNOME Shell は起動を終えた。実物の入力デバイスがある実機で同じことが起こるかは確かめていない。

#### 画面の画像を保存する

`-Session fcitx-candidates` に `-Pictures` を付けると、ゲストに日本語のフォントを足して試験を実行し、途中の画面を 3 枚、`.tools/linux-vm/pictures` に BMP で保存する。変換候補を出したときの画面全体、パレットのウィンドウ、パレットで候補を出したときの画面全体である。初回は `-Prepare` も付けてフォントを取得する。

```powershell
pwsh -NoProfile -File scripts/linux-smoke.ps1 -Prepare -Ubuntu -Pictures -Accel whpx -Session fcitx-candidates
```

フォントは Ubuntu 24.04 の [fonts-noto-cjk](../scripts/linux-ubuntu-fonts.debs)（58.4 MiB）で、ゲストにはゴシック体の Noto Sans CJK だけを入れる。一覧の SHA-256 は noble の Packages から取った。Packages の SHA-256 が InRelease の値と一致することと、InRelease の署名を、上と同じ鍵で確かめてある。試験は xwd で画面を取り出し、圧縮して出力に書き出す。スクリプトはそれを取り出してファイルにする。パレットのウィンドウは、画面全体の画像には写らなかったので、単独で取り出す。xwd が取り出した画像は、画面全体が 1 画素 24 ビット、パレットのウィンドウが 32 ビットだった。

![Linux 版でかなを変換している画面。変換中の行のすぐ下に候補の一覧が出ている](images/linux-candidates.png)

この画像で、ウィンドウの日本語の表示、変換中の文字、行のすぐ下に出る候補の一覧を目で確かめた。`-Pictures` を付けないゲストでは、日本語の文字はどれも、文字の番号を書いた四角で表示される。

`-Session ibus-candidates` に `-Pictures` を付けても、同じ場面の 3 枚を保存する。

![Linux 版で IBus と Mozc を使ってかなを変換している画面。変換中の行のすぐ下に、Mozc の描く候補のウィンドウが出ている](images/linux-ibus-candidates.png)

この画像の候補のウィンドウは Mozc が描いたもので、左の列に候補の番号が並び、候補の文字が変換中の文字列の左端にそろっている。

`-Session ibus-gnome` に `-Pictures` を付けると、候補の一覧を出したときの GNOME Shell の画面を 2 枚、PNG で保存する。ノートで出したときと、パレットの絞り込み欄で出したときである。GNOME Shell が自分の画面を PNG にするので、xwd は使わない。

![GNOME Shell の上の Linux 版でかなを変換している画面。変換中の行のすぐ下に、GNOME Shell の描く候補の一覧が出ている](images/linux-gnome-candidates.png)

この画像のキャレットは変換中の文字列の左端にあり、一覧は右端の下に出ている。[上に書いた](#gnome-shell-の上で試す)、変換の 1 つ前の状態の位置である。キャレットのある左端の下に出た実行もある。

画像から、表示の不具合を 2 つ見つけて直した。集中モードのボタンの記号（U+26F6）は、ゲストに入る DejaVu と Noto Sans CJK のどのフォントにもなく、フォントを足したゲストでも四角で表示されていた。DejaVu Sans にある記号（U+25A3）に替えた。コマンドパレットは、ショートカットを GTK に渡す書き方（`<Ctrl><Shift>o`）のまま表示していた。ウィンドウのほかの場所と同じ書き方（Ctrl+Shift+O）に直した。

![コマンドパレット。コマンドの名前の右にショートカットが出ている](images/linux-palette.png)

### Windows と Debian の同時接続

両方の CLI をビルドした後、PowerShell 7.4 以上で `./scripts/linux-smoke.ps1 -Prepare -CrossSync` を初回に実行する。2 回目からは `-CrossSync` だけでよい。このモードは GTK の操作試験を省き、仮想マシン内の Server に Windows と Linux から同時に接続する。カーネルに対応する Debian のドライバーを追加取得する。QEMU は外向き接続を制限し、Windows の 127.0.0.1 にのみ一時ポートを開く。サーバーの TLS 終端はゲスト内にあり、証明書の検証を通常通り行う。

初回確認、本文と添付の転送、同じ行の編集と「両方を保持」、端末の失効を使い捨てのデータで確認する。実行中のシリアル出力には一時招待を含むので共有しない。終了時に招待行を除去する。

### 起動時間とメモリーを測る

Linux の実機では、リリースビルドのあるフォルダーを渡して、画面のあるセッションで実行する。[パッケージ](#debian-と-ubuntu-のパッケージ)で入れた場合は次のとおり。

```sh
scripts/measure-linux.sh /usr/lib/sanukite > linux-local.json
```

一時フォルダーに約 100 MiB のノートを作り、ウィンドウを 22 回開いて閉じる。終わるまで操作は要らない。利用者のノートと Sanukite の設定は読まず、最後に一時フォルダーを消す。結果には、OS とカーネルの版、CPU の名前、描画方式、[起動、メモリー、検索の値](verification.md#linux-のゲストでの起動とメモリ)が入る。1 万件での無名ページが[基準](clients.md#性能の合格基準)の 100 MB を超えると失敗する。GL を CPU で描く環境では、基準を適用しない。

QEMU のゲストでは次のように測る。Cairo と GTK が選ぶ描画方式で 1 回ずつ測り、`.tools/linux-vm/measure-cairo.json` と `measure-chosen.json` に保存する。

```powershell
pwsh -NoProfile -File scripts/linux-smoke.ps1 -Accel whpx -Ubuntu -Measure
```

### 仮想カメラで招待 QR を読み取る

`-Camera` を付けると、Debian 12 のゲストにカメラが 2 台加わり、操作試験の最後に[招待 QR の読み取り](#sanukite-server-の招待をカメラで読み取る)の手順が加わる。`-Session`、`-Ubuntu`、`-CrossSync` とは併用できない。

```powershell
pwsh -NoProfile -File scripts/linux-smoke.ps1 -Prepare -Camera -Accel whpx
```

`-Prepare` は、[7 個のパッケージ](../scripts/linux-camera.debs)（合計 68.1 MiB）を追加で取得する。ゲストが起動するカーネルと同じ版（6.1.176-1）のカーネルのパッケージ、v4l-utils とそのライブラリ 3 つ、qrencode とそのライブラリである。一覧は Debian 12.15 の Packages から作った。Packages の SHA-256 が InRelease の値と一致することと、InRelease の署名を確かめてある。カーネルのパッケージは、展開すると 391 MiB になる。ゲストに入れるのは、その中の 12 個のモジュール（合計 1.9 MiB）だけである。ゲストのカーネルは Debian のインストーラーのもので、インストーラーの初期 RAM ディスクにある 657 個のモジュールには映像のドライバーがない。

カメラの役は、Linux カーネルにある映像の試験用ドライバー vivid が務める。12 個のモジュールは、vivid と、vivid が必要とする 11 個である。vivid は、HDMI 出力に書き込まれた画像を HDMI 入力から返すように設定できる（`loop_video`）。試験は、QR を qrencode で作って 1280×720 の画像にし、v4l2-ctl で出力に書き込み続ける。クライアントは入力の側を、実際のカメラと同じ手順で開く。

クライアントがカメラを使っているかどうかは、v4l2-ctl で入力の形式を設定してみて判定する。クライアントが画像を受け取っているあいだ、vivid はこの設定を `Device or resource busy` で断った。クライアントがどの形式で受け取ったかは、読み取りの後に入力の形式を調べて判定する。クライアントは、カメラがいま設定されている形式を最初に求めるので、試験は読み取りの前に 2 台目の入力と出力を同じ形式にしておく。クライアントが別の形式を求めていれば、入力の形式はその形式に変わっている。

vivid が画像に重ねる文字は消してある（`osd_text_mode`）。重ねたままのとき、入力から受け取った画像は、書き込んだ画像と 32,458 バイト違っていて、クライアントは 60 秒たっても QR を読み取らなかった（2 回）。消した後は、受け取った画像が書き込んだ画像とバイト単位で一致した。

カメラの切り替えは、最初は一覧（GtkDropDown）で作った。キーボードで一覧を開いて下矢印と Enter を送る手順は、8 回のうち 7 回で失敗した。失敗した回のうち、カメラの状態を調べた 6 回では、クライアントは 1 台目を使い続けていた。原因は調べていない。押すたびに次のカメラへ替わるボタンに替えた。

Core i7-14700F の PC で WHPX を使うと、デバッグビルドの操作試験は、この手順を含めて 252 秒と 258 秒で通った（2 回）。同じクライアントで、`-Camera` を付けない操作試験は、Debian 12 のゲストで 215 秒、Ubuntu 24.04 のゲストで 225 秒で通った。[日本語入力と Wayland の試験](#日本語入力と-wayland-の試験)も、同じクライアントで、Ubuntu 24.04 のゲストの 11 個が 14 秒から 67 秒、Debian 12 のゲストの 6 個が 14 秒から 50 秒で通った。

確かめていない範囲は次のとおり。

- 実際のカメラでの読み取り。レンズを通した画像には、ぼけ、傾き、明るさのむらがある。試験の画像にはどれもない。
- Motion JPEG のような、圧縮された画像だけを出すカメラ。クライアントはこの形式を受け取らない。
- 1280×720 以外の大きさの画像。
- Ubuntu 24.04 のゲストと CI での実行。この手順は Debian 12 のゲストでだけ動かす。

## 提案をまとめて確認する

「提案と変更」で提案元ごとにノートを選び、差分・変更前・提案・現在の内容を比較する。選択分を承認するか却下できる。承認履歴には作成順に最大 50 件が残り、複数の取り消しや変更前の別名保存ができる。版が変わった場合や未保存の原稿がある場合は該当ノートの処理を保留する。失敗理由を確認して再試行する。

## 分割表示で出る GTK の警告

閲覧と分割を切り替えると編集欄が隠れ、また表示される。この切り替えの直後や、切り替えてすぐに入力したときに、GTK が次の警告を標準エラーに 1 行出すことがある。

```text
Gtk-WARNING **: Trying to snapshot GtkGizmo 0x… without a current allocation
```

この行が指すウィジェットは、編集欄のスクロールバーの内側にある溝の部分。GTK のテキスト欄は、行の検証がまだ済んでいないときに描画が始まると、描画の途中で検証を済ませてスクロール位置を更新する。スクロールバーはその更新を受けて溝の再配置を予約するが、同じフレームの配置はもう終わっているので、溝は配置されないまま描画の順番を迎える。GTK は警告を出し、そのフレームでは溝を描画しない。該当する処理は GTK 4.8.3 と 4.14.5 の `gtktextview.c`、`gtkrange.c`、`gtkwidget.c` にある。

Debian 12 のゲストで、閲覧と分割の切り替えと入力を 160 回繰り返して確かめた。描画の途中で編集欄のスクロール位置が変わったのは 1 回で、警告が出たのもその直後の 1 回だけだった。切り替えずに入力だけを 100 回繰り返したときは 1 件も出なかった。Ubuntu 24.04 のユーザーランドでも同じ警告が出る。警告が出た実行でも、入力した文字はすべて保存され、クライアントは動き続けた。アプリ側では対処していない。

## Linux 実機での確認事項

既存 Vault の複製を使い、GNOME や KDE のセッションでの IBus と Fcitx（Wayland 上の入力、複数の入力メソッドの切り替え、候補ウィンドウの位置を含む）、絵文字、複合文字、マウスでの選択と貼り付け、実際のエディタでの置換、起動と入力性能、読み上げを確認する。部品が読み上げソフトに渡す名前、変換の確定、入力メソッドのオンとオフ、Fcitx 5 の入力メソッドの切り替え、Fcitx 5 と IBus の候補ウィンドウの位置（Xvfb の上）、sway 上の Fcitx 5 と IBus での入力、画面のない GNOME Shell の上の IBus での入力と候補の一覧の位置、Wayland でのキーボードによるコピーと貼り付け、キーリングへの保管とロックの解除、ほかのプログラムによるファイルの置き換えと下書き、改名時のリンク更新案、検索と復帰は自動試験で確かめたが、実機では試していない。外部拡張を隔離できない場合の停止、CLI への実送信、同期先ごとの認証と復旧、課金の照合には対象環境が必要。カメラでの招待 QR の読み取りは、仮想カメラを使う自動試験で確かめたが、実際のカメラでは試していない。`.deb` パッケージの署名は未対応で、rpm などの形式のパッケージは作っていない。
