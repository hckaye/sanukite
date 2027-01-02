# Sanukite 開発引き継ぎ

[操作と画面](README.md) ｜ [実装計画](PLAN.md) ｜ [試験結果と測定条件](docs/verification.md) ｜ [合格条件](docs/clients.md) ｜ [CI](docs/ci.md)

## 2027-01-01　検証版 preview.4

[v0.1.0-preview.4](https://github.com/hckaye/sanukite/releases/tag/v0.1.0-preview.4)（`b0a73be`）で Windows、macOS、Linux、iOS／iPadOS、Android の Release と Debug を公開した。配布物 14 点と `SHA256SUMS` の計 15 点について、GitHub 上のサイズと SHA-256 を手元のファイルと照合した。

実機用 IPA は未署名。macOS 版はアドホック署名のみ。Android は Release と Debug でそれぞれ preview.3 の署名鍵を引き継いだ。

iPhone と iPad でフォントの行をタップしても一覧が開かない場合がある。`main` に反映したフォント行と添付試験の修正（`4b6aa75`）は配布物に含まれない。[配布版の試験結果](docs/verification.md#preview4)を参照。

## 2026-12-29　preview.3 以降の変更

[検索と編集](docs/clients.md#他のエディターを参考にした操作)に、タグやタスク、プロパティによる絞り込み、グラフ、リンクのない言及、ノートの埋め込みを追加した。デイリーノートの保存先・書式・ひな形は保管庫ごとに設定できる。Windows は Ctrl+O でノート名・別名から開き、Ctrl+Shift+F で保管庫全体を検索する。[ショートカット、タブ、書き出し](docs/windows.md)も更新した。

[モバイルのバックグラウンド同期](docs/sync.md)は初回確認後に各保管庫で有効にする。端末内の保管庫が対象。公式同期で過去の版を削除するには、[履歴整理に対応した Worker](docs/official-sync-run.md#保管庫の履歴を整理する) が必要。

[12 月 29 日のローカル試験](docs/verification.md#2026-12-29-の追加実装)の後、これらの変更を preview.4 に収録した。

## 2026-12-27　検証版 preview.3

[v0.1.0-preview.3](https://github.com/hckaye/sanukite/releases/tag/v0.1.0-preview.3)（`38b691c`）で Windows、macOS、Linux、iOS／iPadOS、Android の Release と Debug を公開した。[起動と再ビルド](docs/releases.md) ｜ [今回の試験](docs/verification.md#preview3) ｜ [前の検証版](https://github.com/hckaye/sanukite/releases/tag/v0.1.0-preview.2)

PC の [AI パネル](docs/clients.md#pc-の-ai-パネル)でモデルと推論量を選び、OpenAI 互換 API の接続先を指定できる。Windows の[設定](docs/images/windows-settings.png)は独立したウィンドウになった。[AI 設定](docs/images/windows-ai-settings.png)で API キーの保存を選ぶと、暗号化して `session.json` とは別に保存する。ツリーでの移動、サイドバーの幅調整、本文の初期幅も見直した。

iPhone・iPad 実機用の IPA は未署名。macOS 版はアドホック署名のみ。Android の Release は preview.2 と同じ検証用の鍵で署名した。**正式版の配布と公式同期の販売は保留**。

[Apple 版のビルドと試験](https://github.com/hckaye/sanukite/actions/runs/52113138415)は 1 回の実行で完了した。iPhone シミュレーターの画像添付は自動再試行で、Windows の HTML アプリ表示は単独の再実行で通った。

## 2026-12-26　5 OS の検証版

[v0.1.0-preview.2](https://github.com/hckaye/sanukite/releases/tag/v0.1.0-preview.2)（`c0719d6`）で、Windows、macOS、Linux、iOS／iPadOS、Android の Release と Debug を公開した。シミュレーター用アプリとシンボルを含む配布物 14 点と `SHA256SUMS` のサイズ・SHA-256 を GitHub の記録と照合した。[起動と再ビルド](docs/releases.md) ｜ [今回の試験](docs/verification.md#検証版のビルドと起動) ｜ [前の検証版](https://github.com/hckaye/sanukite/releases/tag/v0.1.0-preview.1)

ツリーの右クリック・長押し、日英表示とフォントの設定、本文の検索と置換、今日のノート、テンプレート、ブックマークを追加した。変更した画面と[参考にした操作](docs/clients.md#他のエディターを参考にした操作)を確認できる。外部で削除されたファイルのパスを再利用しても、未送信の本文は履歴に残る。下書きや競合が未解決のノートは削除を中止する。

[Apple 版の初回試験](https://github.com/hckaye/sanukite/actions/runs/51914602160)の後に、原稿を保護する修正を含めて[再ビルドと試験](https://github.com/hckaye/sanukite/actions/runs/51922871584)を実行した。今回許可された 2 回を使い切った。

iPhone・iPad 実機用の IPA は未署名。macOS 版はアドホック署名のみ。Android の検証版を更新するときは初回と同じ検証用の鍵を使う。**正式版の配布と公式同期の販売は保留**。[残っている確認](#残っている確認)は実機での操作と接続、利用者による比較、実アカウントや配布条件の確認。

## 2026-12-25 までの記録

2026-12-25　[Vault 内の HTML アプリ](docs/vault-apps.md)、リンクの候補表示、添付を OS のビューアで開く操作を追加した。2026-12-23 に回数を決めて CI を実行し、Linux の日本語入力と Wayland、macOS 版のファイルパネル、iPhone と iPad のファイル選択画面の試験をランナーで確かめた。2026-12-24 に iPad のファイル選択画面の試験だけを実行し、Vault として開いているフォルダーの画像も選べた。同じ日に Apple のワークフロー全体を 1 回実行した。iPad の手順は通った。iPhone の手順は、6 つの試験が通った後に、記録を出力するスクリプトの不具合で失敗に終わった。スクリプトを直し、2026-12-25 に iPhone の手順だけを 1 回実行して、最後の照合まで通った。Linux では、入力メソッドの切り替えと変換候補のウィンドウの位置の試験を QEMU のゲストに加え、画面の画像で見つけた表示の不具合を 2 つ直した。画面のない GNOME Shell の上で日本語入力を確かめる試験も加えた。Linux のクライアントは、Sanukite Server の招待 QR をカメラで読み取れるようにし、仮想カメラを使う試験を QEMU のゲストに加えた。Windows のクライアントにも同じ読み取りを入れた。Windows 版は、QR の画像から招待を読み取って登録するところまでを操作試験で確かめたが、カメラから画像を受け取る部分は、カメラのある PC がなく、動かしていない。**一般配布・公式同期の販売は保留**。最初の動作確認にはコピーした Vault を使う。

- [拡張の動作試験](docs/ci.md)を 5 OS に広げた。Windows の手元では日本語・絵文字を含むノートで変換後の全文と権限の取り消しを確認した。計測値は [検証記録](docs/verification.md#javascript-コマンドの初回実行) を参照。

- [単体 Server の作成](docs/server-run.md#ソースからビルド)は PowerShell 7.4 以降で `./scripts/package-server.ps1 -Build`。Windows x64 と Linux x64 の単体アーカイブを手元で作成した。実行ファイル 1 個、手順書とライセンスだけを含み、Server のデータや設定は収録しない。Windows は起動を確認した。3 OS × 2 CPU の [CI](.github/workflows/server.yml) は 6 種とも[通った](https://github.com/hckaye/sanukite/actions/runs/51003533854)。署名や配布は行わない。

- 自前 Server の招待は、5 OS で接続前に HTTPS の接続先を表示する。共通の [inspectInvite](docs/bridge.md) は通信せず、招待を消費しない。招待の変更で PIN 欄を空にする。Windows、Android エミュレータ、iPhone シミュレータで表示用の URL と登録先が一致した。`--auth qr,pin` と `pair --method pin` の組み合わせでは PIN を含まない招待 QR も表示できる。全員に PIN を必須にする場合は `--auth pin` を使う。

- [自前 Server](docs/server-run.md#登録方法を選ぶ) は初期設定で QR を使う。`--auth qr,pin,oidc --oidc-config ./oidc.json` で 3 方式を併用できる。`--auth pin` の初回は対話端末でそのまま PIN を設定できる。OIDC は管理端末でログインし、UserInfo の `sub` を Vault ごとに照合して使い切りの招待を発行する。
- `--auth closed` を指定して再起動すると新規登録が止まる。設定を DB に保存し、変更すると未使用の招待が失効する。登録済みの端末は引き続き同期でき、`revoke` で個別に失効できる。Windows で対話入力、登録停止後の招待発行拒否、TLS での既存端末の接続を確認した。
- [公式 Sync](docs/official-sync-run.md#公式アカウントとqrログイン) はブラウザと QR で同じ認証基盤を使う。5 OS で QR の取得中からキャンセルでき、端末の現地時刻で有効期限を表示する。WinUI の実際のダイアログでキャンセル後に模擬の承認を返し、破棄と再ログインを確認した。[公式 Worker の CI](https://github.com/hckaye/sanukite/actions/runs/50650103157) は 24 件と dry-run が合格。Google・Apple の実アカウントとカメラは未検証。
- [Linux と Android 35](https://github.com/hckaye/sanukite/actions/runs/50769620085)、[macOS と iPhone](https://github.com/hckaye/sanukite/actions/runs/50769620056) は仮想端末で双方向 TLS 同期が合格。Keystore・Keychain で再接続し、承認前の受信 0 件、競合時の「両方を保持」、解決後の両方のファイルのバイト一致を確認した。[再現手順](docs/ci.md)。
- [Windows 標準ビルド](docs/windows.md#ビルド)を Native AOT に変更。出力先は `dist/windows-x64`。Ryzen 7 8840U の PC には MSVC のリンク用ライブラリがないため、`-PortableLLVM` で ReadyToRun 版を作った。[PC の CI](https://github.com/hckaye/sanukite/actions/runs/50771006517) は Windows・Ubuntu・macOS の全ジョブ合格。[直近の交互計測](docs/verification.md#windows-の発行形式による違い)で起動中央値は ReadyToRun 366 ms、Native AOT 267 ms。索引後のメモリはそれぞれ 123.1 MB、95.9 MB。手元の Windows 11 と異なる環境である点に注意。
- Windows は同じノート内の検索から戻っても Undo が効く。外部変更を含む長文の更新では、前後の一致部分を除いた UTF-16 範囲を更新して原文と照合する。Vault 切替時は同じパスでも再利用しない。Windows と Debian の CLI は[競合・失効も含めた往復試験](docs/linux.md)が通った。
- [Vault 内の HTML アプリ](docs/vault-apps.md)（P7）を実装した。Windows、Linux、Mac、iPhone、iPad は HTML の表示、ソース編集、許可した版の JavaScript 実行、選んだノートの読み取りと変更提案を扱う。Android はスクリプトを止めた表示とソース編集まで。通常の起動と Markdown 編集では WebView を起動しない。AI パネルの「アプリ作成」と MCP の `propose_source` で、AI が書いたファイルを差分で確認してから保存できる。Windows のほかに、Linux は QEMU 上の Debian 12 と Ubuntu 24.04 で、Android は API 36 のエミュレータで動かした。Apple 向けは CI でビルドし、シミュレータの XCTest で確かめた。ただし Apple での JavaScript の実行は、試験を書いただけで、まだ動かしていない。[確認範囲](docs/vault-apps.md#実装の状況)。
- Ubuntu 24.04 では、[AppArmor のプロファイル](docs/linux.md#ubuntu-2404-の-apparmor-プロファイル)を入れないと外部拡張と HTML アプリの表示が使えない。bubblewrap が、作ったユーザー名前空間の中でネットワークを設定できずに終了する。プロファイルを `apps/linux/sanukite.apparmor` に置き、Linux のアーカイブに同梱した。プロファイルがないとき、外部拡張は理由を返し、HTML アプリのウィンドウは理由を表示してソースの編集だけを受け付ける。`sanukite isolation` で隔離が働くかを確かめられる。コミット 4ae8d4a の [PC の CI](https://github.com/hckaye/sanukite/actions/runs/50775034697) が Ubuntu で失敗した原因はこれで、同じカーネルと設定の QEMU ゲストで再現し、プロファイルを入れて解消した。その後の CI では、Ubuntu 24.04 のランナーでも外部拡張と HTML アプリの試験が通った。
- `[[` の入力に続けて、ノート名、別名、見出しの候補を 5 OS で表示する。候補は共通の [linkCandidates](docs/bridge.md) が返す。添付へのリンクは [attachmentFile](docs/bridge.md) が返した Vault 内のファイルだけを OS のビューアで開く。iPhone と iPad にも提案の確認画面を追加した。Windows は自動試験で確認した。Android はエミュレータで、コアが返す候補と添付の内容まで確かめた。Linux は自動試験で、候補の挿入と添付を開く操作を確かめた。Apple 向けは CI の XCTest で、コアが返す候補と添付の解決を確かめた。
- 公式 Sync の Apple 決済では、署名付き取引の証明書の失効を Apple の OCSP で照会する。[手順](docs/billing-setup.md)。模擬の応答を使った試験を含めて 28 件が手元で合格。実際の Apple の応答では確認していない。
- ノートに `[本棚](本棚/index.html)` の形で書いたリンクから HTML アプリが開くようにした。コアはこの形を `./` で始まるパスに直して返すが、4 つのクライアントがその形を扱っていなかった。ソースの保存が終わる前に重ねて保存を指示しても、競合と表示しない。どちらも Windows と Linux の自動試験に加えた（[内容](docs/vault-apps.md#実装の状況)）。
- Linux で分割表示のときに出る GTK の警告は、GTK のテキスト欄が描画の途中でスクロール位置を更新するために出る（[記録](docs/linux.md#分割表示で出る-gtk-の警告)）。WebKitGTK 2.50 以降が廃止した設定には触れないようにし、ページを開くたびに出ていた警告をなくした。
- Windows のメモリの[合格条件](docs/clients.md)は、ほかのプロセスと共有されないページで数えることに決めた。Core i7-14700F と GeForce RTX 4070 Ti SUPER の PC で、Native AOT 版は 1 万件の索引更新後に 53.3 MB（画面に出した状態で 55.2 MB）で、基準の 100 MB に収まる。ワーキングセットの合計は 134.6 MB で、一覧と編集欄だけを置いた WinUI 3 のプログラムでも 111.9 MB になる（[測定](docs/verification.md#デスクトップ-pc-での-native-aot)）。`scripts/measure-windows.ps1` は基準を超えると失敗する。
- Native AOT 版はウィンドウの大きさと最小サイズを設定していなかった。プレゼンターの型の判定が Native AOT では偽になり、ウィンドウが画面に応じた既定の大きさで開いていた。型の判定を使わない形に直し、操作試験に大きさの確認を加えた。それまでのメモリの測定値は、測ったときの画面によって変わっていた（[経緯](docs/verification.md#ウィンドウの大きさとメモリ)）。
- macOS 26 では、外部拡張のワーカーが起動時に終了していた。sandbox-exec のプロファイルが、ダイナミックリンカーによるルートフォルダーの読み取りと、Rust のランタイムによるページの大きさの取得を拒否していた。この 2 つを許可し、CI で外部拡張 2 種と権限の取り消しが通った（[原因と修正](docs/verification.md#macos-26-での外部拡張の隔離)）。その後、macOS 26.7.3 と macOS 15.8.3 の arm64 と x86_64 の 4 種のランナーで同じ試験が通った。macOS 14 は GitHub のホストランナーになく、実行していない。
- iPhone・iPad 版は、メニューに加えた Control+Command+S が iOS 26 のメニューにあるサイドバー切り替えと重複し、シミュレータで起動した直後に終了していた。このショートカットを macOS 版だけに残した。iPad でシステムのショートカットがサイドバーを切り替えることは確かめていない。
- Windows の操作試験は、例のアプリのノートをファイルの改行のまま比べていて、CRLF でチェックアウトする CI で失敗した。コアが返す LF の本文と比べるように直した。
- Linux の[操作試験](docs/linux.md#自動試験)に、リンクの候補、添付を開く操作、改名後のリンク更新案の一括承認を加えた。Debian 12 と Ubuntu 24.04 のゲスト、CI のランナーで通った。
- Linux のクライアントで、日本語入力に関わる不具合を 3 件直した。IBus にキーが届かない、確定した後に保存できない、IBus 1.5.29 で変換した文字が 2 回入る、の 3 件である。パレットが Escape で閉じない不具合も直した。CI の Ubuntu 24.04 に、IBus と Fcitx 5 のそれぞれで Mozc を使う入力と入力メソッドのオンとオフ、Wayland バックエンドでの入力とクリップボード、sway 上の Fcitx 5 と Mozc による入力、gnome-keyring への認証情報の保管とロックの解除、提案の却下と承認の取り消しの試験を加え、すべて通った（[原因と試験の内容](docs/linux.md#日本語入力と-wayland-の試験)）。[GTK の操作試験](docs/linux.md#自動試験)には、ほかのプログラムが開いているノートを置き換える操作と、大小文字だけが異なる名前を持つ Vault も加えた。[合格条件](docs/clients.md)が Linux で特に確認する操作に挙げる 4 つは、どれも自動試験に入った。
- 保存の途中でプロセスが終了すると、書きかけのファイルが Vault に残っていた。ファイルの名前を変更の ID から作り、次に Vault を開いたときに消すようにした（[経緯](docs/verification.md#保存を途中で終了させたときに残るファイル)）。Linux の操作試験に、空き容量のない Vault への保存、保存中のプロセスの強制終了、空き容量のない Server、受信中の Server の強制終了を加え、Debian 12 のゲストと CI の Ubuntu 24.04 で通った。
- Apple の CI に、iPad のシミュレータでの XCTest と、ビルドした macOS 版の起動、キー入力、保存の確認を加えた。macOS 版は続けてメニューとパネルから操作する。メニュー、Vault のパネル、Server との同期、コマンド、提案、版の履歴、リンク、HTML アプリ、AI のパネル、システムのファイルパネルを扱う 19 の手順が通った（[手順と結果](docs/verification.md#macos-版の画面操作)）。HTML アプリのソースについて、保存の重複と、未保存の変更を確認なしで失う経路を確かめる XCTest も加えた。
- macOS 版で、フォルダーを Vault として開く操作と、拡張のフォルダーの選択が、ファイルパネルを開かなかった。シートに付けた 3 つの `fileImporter` のうち、添付のものしか開かなかったためで、1 つにまとめた。ファイルパネルで選んだ添付のリンクがノートに入らない不具合もあった。アプリは Vault への操作のあいだ本文を編集できない状態にしていて、テキストビューはその状態では変更を受け付けない。操作の状態を解いてから挿入するように直し、[コミット 44047fe の実行](https://github.com/hckaye/sanukite/actions/runs/51353845602)で、ファイルパネルを使う 3 つの手順が通った（[経緯](docs/verification.md#macos-版の画面操作)）。
- Apple の CI に、iPhone と iPad のシミュレータで、システムのファイル選択画面からフォルダーを Vault として開き、画像を添付し、Vault を書き出す 6 つの UI 試験を加えた（`scripts/ios-files.sh`）。Vault として開いているフォルダーの画像は、選択画面が受け付けず、ファイルプロバイダーは項目がないというエラーを返していた。iOS の読み取りの調整を、ほかのプロセスに先に変更を保存させない形（`withoutChanges`）にした。その後の[コミット 703f511 の実行](https://github.com/hckaye/sanukite/actions/runs/51410404810)で、iPhone では 6 つとも通った。iPad では、シミュレータの起動から 15 分あまり、選択画面がこの画像を受け付けなかった実行がある。試験は 30 秒ごとにタップし直す形にし、[コミット 4556972 の実行](https://github.com/hckaye/sanukite/actions/runs/51475328142)では 10 回目のタップで選べた。受け付けない原因は分かっていない（[経緯](docs/verification.md#iphone-と-ipad-のファイル選択画面)）。タップを 20 回までにした形は、[コミット 4dac5a0 の実行](https://github.com/hckaye/sanukite/actions/runs/51606743305)で確かめた。iPad は 2 回目のタップで選べて通った。iPhone は 4 回目のタップで選べて 6 つの試験が通ったが、スクリプトが記録の出力の途中で終了し、手順は失敗になった。出力を `head` で打ち切るパイプラインが、`set -o pipefail` のもとでスクリプトを終了させていた。打ち切りを awk に替えた。直したスクリプトは、[コミット df2d0ac の実行](https://github.com/hckaye/sanukite/actions/runs/51680206793)で iPhone の手順だけを実行して確かめた。3 回目のタップで選べて、6 つの試験と、ノートと添付の照合が通った。
- 状態のない Vault を初めて開くときに複数の操作が重なると、「database is locked」で失敗することがあった。macOS 版の最初の起動で画面に出て見つかった。新しいデータベースの準備を 1 接続ずつに限り、書き込むトランザクションが開始時にロックを取るように直した（[原因と確認](docs/verification.md#vault-を初めて開くときに重なる操作)）。
- 外部拡張のワーカーが 1 回のコマンドのあいだに持つメモリの最大値を、拡張の動作試験で測るようにした。CI のランナーでは 1.6 MiB から 5.8 MiB だった（[測り方と値](docs/verification.md#外部拡張のワーカーのメモリ)）。
- Linux の Wayland で、ノートの欄が入力メソッドに知らされない起動が CI で 1 回あった。クライアントがテキスト入力を sway に求める時機を、ウィンドウを作る前に移した。この失敗は、CPU を 4 つ割り当てた QEMU のゲストで再現した。直す前のクライアントは、Ubuntu 24.04 のパッケージで作ったゲストで、40 回の起動のうち 10 回から 16 回、sway からフォーカスの通知を受けなかった。直した後は 40 回とも受けた。日本語入力と Wayland の 5 つの試験と GTK の操作試験は、Windows の PC から QEMU のゲストで実行できるようにした（`scripts/linux-smoke.ps1` の `-Session` と `-Ubuntu`）。ゲストは Debian 12 か Ubuntu 24.04 のパッケージで作り、IBus の試験は Ubuntu のほうでだけ実行できる。修正後のクライアントで、どちらのゲストでも全部が通った（[原因と確認](docs/linux.md#日本語入力と-wayland-の試験)）。
- Linux の GTK の操作試験は、WHPX のゲストで、パレットを「承認」で絞り込む手順が 8 回のうち 5 回止まった。パレットが開いた直後に打った 1 文字目が欄に入らないためで、1 秒待ってから打つようにした（[測定](docs/linux.md#自動試験)）。
- Linux のゲストの操作試験は、既定の TCG では 1,373 秒かかり、スクリプトの上限の 300 秒で打ち切られていた。WHPX では 213 秒から 272 秒である（どちらもデバッグビルド）。上限を、WHPX では 600 秒、TCG では 2,700 秒にした（[測定](docs/linux.md#自動試験)）。Ubuntu 24.04 のパッケージは、`archive.ubuntu.com` から消えた古い版を Launchpad から取得する。
- Windows の操作試験は、WebView2 の最初の起動を 20 秒しか待たず、CI で 1 回失敗した。合格したジョブでも表示までに 6.0 秒から 15.7 秒かかっていた。待ち時間を、アプリがランタイムの起動を待つ 30 秒より長い 60 秒にした。
- Linux の[日本語入力の試験](docs/linux.md#日本語入力と-wayland-の試験)に 4 つを加えた。sway の上の IBus での入力、Fcitx 5 の 3 つの入力メソッドの切り替え、IBus の 2 つのエンジンの切り替え、Fcitx 5 が変換候補を並べるウィンドウの位置である。切り替えの 2 つは、変換の途中での切り替えも扱う。Ubuntu 24.04 のパッケージで作るゲストで 4 つとも、Debian 12 のゲストで Fcitx の 2 つが通った。CI のワークフローには入れておらず、ランナーでは実行していない。
- Linux のゲストに日本語のフォントを足して、試験の途中の画面を画像で保存できるようにした（`scripts/linux-smoke.ps1` の `-Pictures`）。[画像](docs/linux.md#画面の画像を保存する)で日本語の表示と候補の一覧を確かめ、表示の不具合を 2 つ直した。集中モードのボタンの記号が四角で表示されていたことと、コマンドパレットがショートカットを `<Ctrl>n` の書き方のまま表示していたことである。
- Ubuntu 24.04 の GNOME Shell 46 を QEMU のゲストに画面なしで起動し、その上で、IBus と Mozc による日本語入力と、GNOME Shell が描く候補の一覧の位置を確かめる試験を加えた（`scripts/linux-smoke.ps1` の `-Ubuntu -Session ibus-gnome`、[内容](docs/linux.md#gnome-shell-の上で試す)）。クライアントに直す箇所はなかった。クライアントの外の動作が 3 つ分かった。Mozc がかなを受け付けているあいだは、Super+Space を押しても入力ソースが替わらず、全角の空白が入る。候補の一覧の横の位置が、変換の 1 つ前の状態のキャレットの位置になることがある。起動の途中で入力デバイスが増えると、GNOME Shell が何も描かなくなる。3 つ目は、試験が仮想のキーボードを作る時機を遅らせて避けた。CI のワークフローには入れておらず、ランナーでは実行していない。
- Xvfb の上の IBus で、Mozc が描く変換候補のウィンドウの位置を確かめる試験を加えた（`scripts/linux-smoke.ps1` の `-Ubuntu -Session ibus-candidates`、[内容](docs/linux.md#日本語入力と-wayland-の試験)）。ウィンドウは行のすぐ下に出て、クライアントに直す箇所はなかった。Ubuntu 24.04 のパッケージで作るゲストで 3 回続けて通った。CI のワークフローには入れておらず、ランナーでは実行していない。
- Linux のクライアントで、Sanukite Server の招待 QR をカメラで読み取れるようにした（[使い方と仕組み](docs/linux.md#sanukite-server-の招待をカメラで読み取る)）。カメラのない PC ではボタンが出ず、招待文字列を貼り付ける。Debian 12 のゲストに、カーネルの試験用ドライバー vivid で 2 台の仮想カメラを作り、操作試験の最後に手順を加えた（`scripts/linux-smoke.ps1` の `-Camera`、[内容](docs/linux.md#仮想カメラで招待-qr-を読み取る)）。招待でない QR では読み取りを続けること、カメラの切り替え、5 つの画像の形式での読み取り、読み取った招待での登録と初回の同期を確かめる。実際のカメラでは試していない。CI のワークフローには入れておらず、ランナーでは実行していない。macOS のクライアントは、カメラでの読み取りに対応していない。
- Windows のクライアントにも、招待 QR をカメラで読み取るボタンを入れた（[使い方と確かめた範囲](docs/windows.md#sanukite-server-の招待をカメラで読み取る)）。QR の検索は Rust のコアに置き、Windows の DLL だけが `sanukite_read_code` として出す。操作試験は、コアの [qr](docs/bridge.md) で作った画像をカメラの画像の代わりに渡し、招待でない QR を断ること、読み取った招待での登録と初回の同期を確かめる。Native AOT と ReadyToRun の両方で通った。開発に使った PC にはカメラがなく、MediaCapture から画像を受け取る部分は一度も動かしていない。カメラのある PC での確認が要る。
- Windows 版に同梱する .NET を 10.0.16 にした。SDK 10.0.303 が持つ 10.0.11 には、Brotli の展開処理に[既知の脆弱性](https://github.com/advisories/GHSA-p3jp-9v83-76w9)がある。アプリ自身のコードは Brotli を使っていない。古い SDK でビルドしても、[プロジェクトの設定](docs/windows.md#ビルド)で新しいランタイムが入る。起動時間とメモリに差はなかった（[測定](docs/verification.md#デスクトップ-pc-での-native-aot)）。
- 2026-12-25 に、招待 QR の読み取りを入れた形（コミット a65f99a）で [PC のワークフロー](https://github.com/hckaye/sanukite/actions/runs/51765774902)を 1 回実行し、Ubuntu、Windows Server、macOS の 6 種のランナーがすべて成功した。その後の 2 つの変更は、この PC でだけ確かめた。同梱する .NET の更新と、Windows でカメラを切り替えている途中にダイアログを閉じたときの処理である。後者はカメラがないと動かないので、ビルドと操作試験が通ることまでしか確かめていない。
- Debian 12 と Ubuntu 24.04 向けの `.deb` を、Windows の PC から作れるようにした（`scripts/package-deb.ps1`、[使い方と試験](docs/linux.md#debian-と-ubuntu-のパッケージ)）。署名はしていない。アプリの一覧の項目、アイコン、Ubuntu 用の AppArmor のプロファイルも入る。QEMU のゲストで、それぞれの `dpkg` による依存の確認、導入、一般ユーザーでの操作試験、入れ直し、削除が通った。Ubuntu のゲストは Ubuntu 自身のカーネルで動かし、ユーザー名前空間の制限が有効な状態で確かめた。`apt` での導入と、GNOME や KDE の画面での表示は確かめていない。
- Linux の操作試験の HTML アプリの手順が、Debian のゲストで 8 回のうち 1 回、アプリの一覧を開く所で時間切れになった。この手順だけが、パレットが開いた直後に待たずに打鍵していた。原因は特定できていない。ほかの手順と同じく 1 秒待つようにした後は、Debian と Ubuntu のゲストで通っている。
- Linux のクライアントの起動時間、メモリー、検索の時間を測るスクリプトを加えた（`scripts/measure-linux.sh`、[使い方](docs/linux.md#起動時間とメモリーを測る)）。Linux のメモリーの基準は、アプリと子プロセスの無名ページで数えることにした。GPU のない QEMU のゲストでは、1 万件で Cairo が 33 MB から 44 MB、CPU で描く GL が 97 MB から 110 MB だった（[測定](docs/verification.md#linux-のゲストでの起動とメモリ)）。GPU のある実機の値はない。
- 画面の部品が読み上げソフトに渡す名前を、Windows と Linux の実行中のクライアントに尋ねて調べる試験を加えた（[Windows](docs/windows.md#ビルド)、[Linux](docs/linux.md#読み上げソフトに渡す名前)）。どちらのクライアントにも、名前のない部品や、題名の代わりに内部のデータを渡す一覧の行があったので直した。Linux では、HTML アプリのページの内容がウィンドウの部品の一覧につながらない不具合も直した。Android にも、エミュレータの上でパネルを順に開いて調べる試験を加えた（[内容](docs/mobile-build.md#android-の部品が読み上げソフトに渡す名前)）。本文とソースの編集欄は、付けていた名前のために、読み上げソフトが中身を読めないおそれがあったので直した。Android の公式同期で復旧キーを控えたことを確かめる欄は、契約のあるアカウントが要るので調べていない。Apple の画面はコードを読んで調べ、競合の統合の欄 1 つに名前を加えた。[コミット 12cfe7e の実行](https://github.com/hckaye/sanukite/actions/runs/51795227457)でビルドが通ったが、VoiceOver に渡る名前は確かめていない。どの OS でも、読み上げソフトで実際に聞く確認はしていない。
- 開いているノートを削除した後の起動を直した。Android では、次の起動で「直前のノートを開けません」と表示された。エミュレータで再現し、直した後に出なくなることを試験で確かめた。Apple では、コードを読むと、利用者が選んだフォルダーの場合に、フォルダーが開かず一時メモに切り替わる作りだった。ノートをほかのアプリや端末が削除した場合も同じである。どちらの場合もフォルダーを開くように直し、削除した後の記録の試験を XCTest に加えた。[コミット 12cfe7e の実行](https://github.com/hckaye/sanukite/actions/runs/51795227457)で、この試験が iPhone と iPad のシミュレータで通った。利用者が選んだフォルダーが開くことは、画面では確かめていない。Windows と Linux は、コードを読むと、ノートを削除した時点で記録を消していた。
- Android で、下まで送ったパネルから別の長いパネルを開くと、途中から表示される不具合を直した。エミュレータで再現し、直した後に先頭から表示されることを試験で確かめた。
- 戻り先のノートがほかのアプリや端末によって削除されていると、「戻る」が失敗し、それより前のノートにも戻れなかった。削除されたノートを飛ばすように 4 つのクライアントを直した。Windows、Android、Apple は、改名したノートを履歴の中で古い名前のまま探していたので、これも直した。Windows と Linux では、タブを閉じたときに次に開くノートも、残っているものから選ぶ。Windows、Linux、Android は、直す前の失敗を再現し、直した後に通ることを自動試験で確かめた。
- Linux で、ほかのプログラムが Vault に加えたノートは、F5 を押すまで一覧と検索に出なかった。Vault のフォルダーを見張るようにした（[範囲](docs/linux.md#主な操作)）。Debian 12 と Ubuntu 24.04 のゲストの操作試験に加えた。
- Apple のクライアントで名前を変更したときに、ほかのノートのリンクの更新案を出すようにした。ほかの 3 つのクライアントには以前からあった。この変更と「戻る」の修正を一緒に確かめる XCTest を 1 件加えた。
- 下書きをノートとして保存した後も下書きが残り、元のノートの変更が同期で送られなくなる場合があった。コアは、下書きがあるノートを、確認が済むまで送信の対象から外す。Windows の CLI と手元の Server で、下書きを消すまで変更が送られないことを確かめた。Apple は、回収した下書きを消していなかった。Linux、Android、Apple は、保存できなかった本文を別のノートに保存したときに、同じ内容の下書きを残していた。どちらの場合も、ノートとして保存した後に下書きを消すようにした。Linux と Android は、直す前の失敗を再現し、直した後に通ることを自動試験で確かめた。Apple は、回収した下書きをノートに保存した後の状態を確かめる XCTest を 1 件加えた。
- GitHub Actions のランナーの利用枠を節約するため、2026-12-22 の途中から、push で CI を起動していない。関連ファイルを含む push は CI を起動するので、コミット 5c2aaa7 より後のコミットは、メッセージに `[skip ci]` を入れた push で送った。GitHub は、この文字列がコミットメッセージにある push ではワークフローを起動しない（[GitHub の説明](https://docs.github.com/en/actions/managing-workflow-runs-and-deployments/managing-workflow-runs/skipping-workflow-runs)）。ランナーで実行するときは、Actions の画面か `gh workflow run` で起動する。2026-12-23 に、回数を決めて手動で起動した。Rust と PC のワークフローを 1 回、Apple のワークフローを 6 回で、決めた回数は使い切っている。2026-12-23 の時点で各ワークフローが最後に通った実行は、[Rust と PC](https://github.com/hckaye/sanukite/actions/runs/51334890153)（コミット 3ecb332）、[Apple](https://github.com/hckaye/sanukite/actions/runs/51029930075)（c801682）、[Android](https://github.com/hckaye/sanukite/actions/runs/51020017811)（207e878）、[単体 Server](https://github.com/hckaye/sanukite/actions/runs/51003533854)、[公式同期](https://github.com/hckaye/sanukite/actions/runs/50920944132) である。Apple 以外は、その実行の後に対象のファイルが変わっていない。2026-12-23 に Apple のすべての手順を最後に実行したのは[コミット 703f511 の実行](https://github.com/hckaye/sanukite/actions/runs/51410404810)で、iPad のファイル選択画面の試験だけが失敗した。2026-12-24 には、iPad のファイル選択画面の試験だけを 3 回まで実行することにし、3 回とも使った。1 回はランナーとの通信が切れて試験まで進まず、残りの 2 回は通った（最後は[コミット 4556972 の実行](https://github.com/hckaye/sanukite/actions/runs/51475328142)）。その後に、試験のタップを 20 回までに増やし、実験のための試験とアプリの読み取りの切り替えを外した。同じ日に、この形を確かめるために、Apple のワークフロー全体を 1 回だけ起動した（[コミット 4dac5a0 の実行](https://github.com/hckaye/sanukite/actions/runs/51606743305)）。macOS 版の操作、iPhone と iPad の XCTest、iPad のファイル選択画面の手順は通り、iPhone のファイル選択画面の手順は、スクリプトの不具合で失敗した。この 1 回も使い切っている。2026-12-25 には、直したスクリプトを確かめるために、iPhone のファイル選択画面の手順だけを 1 回起動し（[コミット df2d0ac の実行](https://github.com/hckaye/sanukite/actions/runs/51680206793)）、通った。この 1 回も使い切っている。その後、PC のワークフローを 1 回だけ起動し（[コミット a65f99a の実行](https://github.com/hckaye/sanukite/actions/runs/51765774902)）、通った。この 1 回も使い切っている。さらに、Apple のワークフロー全体を 1 回だけ起動し（[コミット 12cfe7e の実行](https://github.com/hckaye/sanukite/actions/runs/51795227457)）、すべての手順が通った。この 1 回も使い切っている。
- OS 別の修正点は [検証記録](docs/verification.md) に集約した。WinUI の Native AOT には C#/WinRT のコレクション用コード生成が必要。GTK 4.14 では長文の記号を非表示にするとバイト位置を誤るため、透明表示と幅の縮小を併用する。

## 残っている確認

残りは、実機、人の操作、事業者や各サービスのアカウント、CI のランナーのどれかが要る。

1. **画面表示、入力、復帰を実機で試す。** Core i7-14700F の Windows 11 では、Native AOT 版を画面に出した状態で、入力の受け付けまでが中央値 239 ms、p95 269 ms、その後の最初のフレームまでが中央値 287 ms、p95 329 ms だった（[測定](docs/verification.md#画面を出した状態)）。キーボードと日本語 IME を使った入力、スクロール、読み上げソフトでの操作は人が確かめる。Ryzen 7 8840U の Windows 11 では ReadyToRun 版だけを測っており、非表示起動の中央値が 497 ms、p95 が 521 ms、約 1 MiB の初回表示が 1,702 ms、中央の追記反映が 505 ms、同じ内容への復帰が 4.9 ms だった（[生データ](docs/measurements/windows-processes.json)）。試作で原文照合は約 7 ms、時間の大半は WinUI の本文取り込みと挿入にかかった。範囲を隣の文字まで広げた置換は効果がなく採用していない。Ryzen 7 8840U の PC では Native AOT 版を測っていない。Linux の Wayland、キーリング、IBus と Fcitx 5 の入力、外部拡張の隔離は CI で確かめたが、実機では確かめていない。GNOME は、画面のない GNOME Shell 46 を QEMU のゲストに起動して IBus の入力を確かめたところまでで、gnome-session のある実際のセッションと KDE のセッションは確かめていない。分割編集時に一度出た GTK の警告は再現でき、原因は GTK のテキスト欄が描画の途中でスクロール位置を更新することだった（[記録](docs/linux.md#分割表示で出る-gtk-の警告)）。内容と保存には影響しない。モバイルは外部フォルダーの権限失効と再接続、オフライン編集、中断復帰、競合時の下書き保持を優先する。速度と [Obsidian 利用者による操作比較](docs/ux-study.md) は両方とも必須。
2. **異なる OS で同じ Server に接続する。** 試験用 LAN で Windows・Linux から始め、iOS・Android を加える。端末ごとに招待を再発行し、確認前の転送 0 件、承認後の本文と添付、切断中の同時編集、再接続、競合コピー、失効を照合する。Windows と Debian、Linux と Android、macOS と iOS のペアごとのループバック試験は通過。物理端末の同時接続と実際の LAN は未確認。Linux のカメラでの招待 QR の読み取りは、QEMU のゲストの仮想カメラでだけ確かめた。Windows では、カメラから画像を受け取る部分を一度も動かしていない。どちらも、実際のカメラで、Server の画面に出た QR を読み取れるかは確かめていない。
3. **外部サービスと配布条件を確認する。** 下記の登録、実課金環境の試験、運用費の確定、配布前レビューが済むまで販売を有効化しない。ストア審査、ストアでの公開、公式サービスのデプロイは行っていない。Codex と Gemini CLI への「アプリ作成」の依頼は、各サービスの実際のアカウントで送信することになるので実施していない。

4. **実機の iPhone と iPad で、Vault として開いているフォルダーのファイルを選択画面から選ぶ。** iPad のシミュレータでは、起動から 15 分あまり、選択画面がこのフォルダーの画像を受け付けなかった実行がある。iPhone のシミュレータでも、3 回続けて受け付けなかった実行がある。そのあいだ、ファイルプロバイダーは、選択画面やアプリが URL を求めた項目がないと答えた。Vault として開いていないフォルダーの画像でも起こり、時間が経つと同じ画像を選べた。試験は 30 秒ごとにタップし直す形にして、[コミット 4556972 の実行](https://github.com/hckaye/sanukite/actions/runs/51475328142)で通った。受け付けない原因と、実機で同じことが起こるかは分かっていない（[経緯](docs/verification.md#iphone-と-ipad-のファイル選択画面)）。タップを 20 回までに増やした形は、[コミット 4dac5a0 の実行](https://github.com/hckaye/sanukite/actions/runs/51606743305)の iPad で通った。iPhone では 6 つの試験は通ったが、その後にスクリプトが途中で終了し、ノートと添付の照合は実行されなかった。スクリプトを直した後、[コミット df2d0ac の実行](https://github.com/hckaye/sanukite/actions/runs/51680206793)で iPhone の手順だけを実行し、照合まで通った。この実行でも、最初の 2 回のタップは受け付けられなかった。Linux の日本語入力と Wayland の 5 つの試験、macOS 版のファイルパネルの操作は、2026-12-23 の実行でランナーでも通った。Linux の試験のスクリプトは、その後に共通の手順をまとめ直して 6 つの試験を加えた。まとめ直した形は、[2026-12-25 の実行](https://github.com/hckaye/sanukite/actions/runs/51765774902)で、前からある 5 つの試験と GTK の操作試験がランナーでも通った。加えた 6 つは QEMU のゲストでだけ通っており、CI のワークフローには入れていない。

## 手元で再開する

リポジトリ直下で実行する。各 SDK、生成したバインディング、`dist/`、テスト用の認証情報は Git に含めていない。ビルド環境は [Windows](docs/windows.md)、[Linux](docs/linux.md)、[Android・Apple](docs/mobile-build.md) を参照する。

```sh
cargo test --workspace --locked --all-targets
cargo build --locked --release -p sanukite-server
```

Windows では PowerShell 7.4 以降から次を実行する。

```powershell
./scripts/build-windows.ps1
./dist/windows-x64/desktop/Sanukite.Desktop.exe
./scripts/measure-windows.ps1 > windows-local.json
```

計測は使い捨ての Vault と新規プロセス 20 回を使う。比較用に [今回の生データ](docs/measurements/windows-processes.json) を残した。Linux は [ビルドと仮想環境の手順](docs/linux.md) に従う。公式同期は Node.js 24 と pnpm で `services/sync` に移動し、`pnpm install --frozen-lockfile`、`pnpm test`、`pnpm run check` の順で試す。最後のコマンドは dry-run。

## 実装の所在と確認範囲

| 範囲 | 入口と確認状況 |
| --- | --- |
| Vault と同期 | [共通コア](crates/core)、[通信](crates/transport)、[単体 Server](crates/server)。Rust は 48 件合格。[起動・復元手順](docs/server-run.md)。自前 Server の管理者は本文を読める。 |
| ネイティブ UI | [Windows](apps/windows) は Release（Native AOT）と Debug で各 120 項目。招待 QR の読み取りは、作った画像を渡す形でだけ確かめ、カメラの画像では確かめていない。[Linux](apps/linux) は QEMU・Xvfb 上の Debian 12 と Ubuntu 24.04 で、編集、同期、HTML アプリの表示と実行を確認した。CI の Ubuntu 24.04 では、IBus と Fcitx 5 の日本語入力、Wayland、キーリングも確認した。日本語入力と Wayland の試験は、Debian 12 と Ubuntu 24.04 のパッケージで作るゲストでも実行できる（IBus は Ubuntu のほうだけ）。入力メソッドの切り替えと変換候補のウィンドウの位置は、この 2 つのゲストでだけ確かめた。画面のない GNOME Shell の上の IBus の入力は、Ubuntu 24.04 のゲストでだけ確かめた。カメラでの招待 QR の読み取りは、Debian 12 のゲストの仮想カメラでだけ確かめた。[Android](apps/android) はホスト JVM 20 件と APK ビルドが合格し、API 36 のエミュレータで端末上の試験 17 件を実行した。[Apple](apps/apple) は CI で macOS と iOS のアプリをビルドし、[今回の実行](https://github.com/hckaye/sanukite/actions/runs/51865182397)で iPhone のシミュレータ 21 件、iPad のシミュレータ 20 件に合格した。macOS 版は起動、ノートへの入力、保存に続けて、システムのファイルパネルを使う操作を含む、メニューとパネルからの 19 の手順を確かめた。iPhone と iPad のシミュレータでは、ファイル選択画面でフォルダーと画像を選ぶ 6 つの UI 試験を実行し、どちらでも 6 つとも通った。Vault として開いているフォルダーの画像は、どちらでも、選択画面が受け付けるまでタップし直した実行がある。 |
| 外部同期 | [接続コード](crates/providers) と [登録手順](docs/providers.md)。GitHub・Dropbox・OneDrive・Google Drive・Box は実アカウント未検証。Box は認可中継が必要。iCloud は OS のフォルダー連携が使える環境に限る。 |
| AI と拡張 | PC は AI 専用パネルで Codex・Claude Code・Gemini CLI を選ぶ。3 種の代替 CLI で 2 往復と「アプリ作成」の提案を確認。実物は Claude Code に「アプリ作成」を 1 回送っただけで、Codex と Gemini CLI への送信、許可、停止は未検証。[外部 MCP](docs/clients.md) と [JavaScript 拡張](docs/plugins.md)。Windows、Linux、macOS の CI で、2 種の外部拡張と権限取り消しを確認した。macOS は 26 と 15 を、それぞれ arm64 と x86_64 で実行した。 |
| 公式 Sync と広告削除 | [サービス](services/sync) は [CI](https://github.com/hckaye/sanukite/actions/runs/50920944132) で 28 件と dry-run に合格。モバイルの広告削除は買い切り、同期は任意のサブスク。[課金設定](docs/billing-setup.md)、[運用・販売判定](docs/official-sync-run.md)、[収支試算表](docs/Sanukite-Sync.xlsx)。0 人・少人数を含む実費と保守時間が未確定で、全人数での黒字は未証明。 |
| 権利と配布 | [LICENSE](LICENSE) に適用範囲を記載。共通コア・PC・Server は Apache-2.0。モバイル固有コードは [ストア配布許可制の案](LICENSE-MOBILE)。権利者、損害請求の条件、依存物、プライバシー表示、署名、審査は [配布方針](docs/distribution.md) に沿って確認する。 |
