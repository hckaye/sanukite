# 継続的インテグレーション

[実装計画](../PLAN.md) · [Windows](windows.md) · [Linux](linux.md) · [モバイルと Mac](mobile-build.md) · [課金](billing-setup.md)

関連するファイルを変更したプルリクエスト、main または master への push、Actions 画面からの手動実行で起動する。同じワークフローとブランチまたはプルリクエストの古い実行は中止する。ドキュメントだけの変更では起動しない。パスで実行を絞るため、ブランチ保護の必須チェックに設定するときは未起動の扱いを確認する。

| 定義 | ランナー | 確認する内容 |
| --- | --- | --- |
| [Rust と PC](../.github/workflows/desktop.yml) | Ubuntu 24.04、Windows Server 2025、macOS 26 と macOS 15（それぞれ arm64 と Intel） | ワークスペースのテスト、TLS と同期、外部プロバイダーの模擬応答、CLI・コア・拡張ホスト・単体 Server の Release ビルドと Server の起動引数 |
| 同上 | Windows | [Windows の手順](windows.md#ビルド)で ReadyToRun 版と Native AOT 版をそれぞれ ZIP 化。その前に WebView2 ランタイムの有無をレジストリで調べ、無ければ Microsoft の配布元から入れる。両方で初回同期、編集、[HTML アプリ](vault-apps.md#windows-で確かめた項目)の表示と実行、AI の模擬 CLI 3 種、外部拡張 2 種と権限取り消しを確認。同じ 1 万件の Vault で各 20 回の起動、子プロセスを含むメモリ、検索、長文更新を比較し、[共有されないページ](clients.md)が 100 MB を超えると失敗する。Native AOT 版と、[アプリの機能を持たない WinUI 3 のプログラム](verification.md#winui-3-の最小構成との比較)のワーキングセットをページの種類別に数える |
| 同上 | Ubuntu | ビルドしたプログラムに [AppArmor のプロファイル](linux.md#ubuntu-2404-の-apparmor-プロファイル)を入れてから、外部拡張 2 種と権限取り消しを確認。GTK 4 と GtkSourceView 5 をリンクし、拡張ホストを同じディレクトリに配置。Xvfb 上で GTK の入力と再起動、ローカル Server との同期、WebKitGTK での [HTML アプリ](vault-apps.md#linux-で確かめた項目)の表示と実行、リンクの候補、添付を開く操作、改名後のリンク更新案の一括承認、却下、承認の取り消し、ほかのプログラムによるノートの置き換え、大小文字だけが異なる名前の扱いを確認。空き容量のない Vault への保存と、保存中のプロセスの強制終了も CLI で確認。Server は、空き容量のない保存先と、受信中の強制終了を確認。試験専用のセッションバスに gnome-keyring を起動し、画面の操作で Server に登録して、再起動後に保管した認証情報で受信する。キーリングをロックしてから起動し、パスワードを入力した後に受信することも確かめる。続く 5 つの手順で、IBus と Fcitx 5 のそれぞれで Mozc による日本語入力と入力メソッドのオンとオフを、画面のない sway で Wayland バックエンドでの入力とクリップボード、20 回の起動でテキスト入力を求める順序、Fcitx 5 と Mozc による日本語入力を確認（[内容](linux.md#日本語入力と-wayland-の試験)） |
| 同上 | macOS | OS の版と CPU を表示し、外部拡張 2 種と権限取り消しを確認。アプリが対象にする macOS 14 はホストランナーにない。失敗したときは、sandbox-exec がワーカーに対して拒否した操作を OS のログから、ワーカーが終了した場所をクラッシュレポートから表示する |
| [単体 Server](../.github/workflows/server.yml) | Windows・Linux・macOS の x64 と Arm64 | 各 CPU 向けの Rust を選択し、登録方法、端末失効、復旧、TLS の試験と Server の単体パッケージ作成・起動を確認 |
| [Android](../.github/workflows/android.yml) | Ubuntu | JDK 21、Android SDK 36、NDK 28.2、cargo-ndk 4.1.2。Kotlin バインディングと arm64-v8a・x86_64 用ライブラリ、単体テスト、デバッグ APK、端末テスト用 APK |
| [Apple](../.github/workflows/apple.yml) | macOS 26 | Swift バインディング、端末用とシミュレータ用ライブラリ、Mac のユニバーサルバイナリ、XcodeGen。配布署名をせず macOS・iOS アプリをビルド。ビルドした macOS 版を[起動](../scripts/mac-launch.sh)し、ウィンドウ、最初の Vault、キー入力と保存を確認。続けてメニュー、Vault のパネル、同期のパネルを操作し、ランナー上の Server と 2 台目の端末を相手に、接続、初回の承認、送受信、接続の解除を確認。コマンド、提案の承認と却下と取り消し、版の履歴、改名と削除、リンク、HTML アプリ、AI のパネル、システムのファイルパネルを使う操作を 1 つずつ試し、失敗した手順があっても残りを試す（[手順と結果](verification.md#macos-版の画面操作)）。次に、HTML アプリのスクリプトを実際の WKWebView で動かす [PageScriptTests](../apps/apple/Tests/PageScriptTests.swift) を Mac で実行。その後に iPhone と iPad のシミュレータで、同じ試験と BridgeTests を実行。iPad では Server との同期の 1 件を除く。続けて iPhone と iPad のシミュレータで、システムのファイル選択画面からフォルダーを Vault として開き、画像を添付し、Vault を書き出す UI 試験を実行（[手順](../scripts/ios-files.sh)、[結果](verification.md#iphone-と-ipad-のファイル選択画面)）。手動で起動するときに `only` を `ipad-files` か `iphone-files` にすると、ビルドの後に、その端末のこの試験だけを実行 |
| [画面](../.github/workflows/screens.yml) | Ubuntu、Windows、macOS | 同じ架空のノートを開いた各 OS の画面を撮り、`screens-` で始まる名前で 14 日間保存する。撮るのは起動、編集、閲覧、検索、各パネル、設定、狭い幅で、日本語と英語、ライトとダークがある。Android は大きな文字とタブレットの幅も撮る。合否は判定しない。画面を変える前と後に手動で起動し、人が見比べる。Actions 画面から対象の OS を選べる |
| [公式同期](../.github/workflows/service.yml) | Ubuntu | Node.js 24、OpenSSL、固定バージョンの pnpm。[ローカルの Worker・SQLite・R2 と隔離復元試験](backup-recovery.md)、課金の模擬応答、Wrangler の dry-run |

[単体 Server の手順](server-run.md#ソースからビルド)は [GitHub のホストランナー](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)と [Rust のホスト対応ターゲット](https://doc.rust-lang.org/rustc/platform-support.html)を使用する。対象は `windows-2025`、`windows-11-arm`、`ubuntu-24.04`、`ubuntu-24.04-arm`、`macos-26-intel`、`macos-26`。アーカイブと SHA-256 の生成はランナー内で行い、バイナリをアップロードしない。

**Rust and desktop** を手動で起動するときに `only` でランナーを選ぶと、そのランナーのジョブだけを実行する。

Android と Apple は独立して実行する。片方の OS だけを修正した場合、もう片方のビルドと試験は中断しない。共通コアと同期試験スクリプトの変更は両方で確認する。

5 OS で同じ [箇条書きコマンド](../plugins/markdown-list/main.js) を試す。日本語と絵文字を含む見出しを選択範囲から外し、香川と讃岐の 2 行だけが変わったことを末尾の改行まで照合する。PC は [外部拡張の試験](../scripts/test-plugins.ps1) で許可後の初回呼び出しを計測し、権限を取り消すと再実行と提案の承認を拒否することも確認する。Android と iOS は同梱版の初回呼び出しを計測し、承認と取り消しまで確認する。ログで `Sanukite markdown-list` を検索すると所要時間が分かる。PC は CLI と隔離プロセスの起動を含み、モバイルはアプリ内からの呼び出しを測る。いずれも計測は提案が返るまでで、描画とユーザーの操作を含まない。

Android の端末試験は関連ファイルを main・master に push したとき、または **Android client** を手動実行して emulator をオンにしたときに走る。プルリクエストでは端末テスト用 APK のビルドまで行う。

**Apple clients** の手動実行で `packages` をオンにすると、macOS、iPhone・iPad 実機、シミュレータの Release と Debug、Debug 用の dSYM を `Sanukite-Apple` という名前で 3 日間保存する。試験用の招待を用意する前に保存するため、ダウンロードできる時点では試験が終わっていないことがある。GitHub Releases に掲載する前に、[必要なファイル](releases.md)がそろい、各試験が通ったことを確認する。

[端末試験スクリプト](../scripts/mobile-sync.sh) は [GitHub ホストランナー](https://docs.github.com/en/actions/reference/workflows-and-actions/variables) で一時的な Vault を作成し、Server にループバック経由で接続する。サンプルには日本語、絵文字と CRLF が含まれる。アプリで Vault を開き直し、初回承認前の転送が 0 件であること、承認後に元のバイト列が届くこと、返信をホスト側で受信できることを試す。ホストが編集分を送る前に、スマートフォンで同じ行を編集する。再接続後は競合が 1 件になることを確認し、「両方を保持」で解決する。再同期後に競合が 0 件となり、両方のファイルが各端末の編集内容とバイト単位で一致することを検査する。物理端末にはインストールしない。

- Ubuntu では Android 35 のエミュレータに [adb](https://developer.android.com/tools/adb) を使って接続する。使い切りの招待をアプリの非公開領域に渡し、AndroidJUnitRunner で編集試験と Android Keystore を使った転送試験を実行する。
- macOS では iPhone シミュレータで同じ試験データを使う。CI のテストビルドだけで `SANUKITE_SYNC_TEST` を設定し、生成物置き場に一時保存した招待を読み、Keychain で接続情報を復元する。

## 権限と範囲

- [GitHub ホストランナー](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)だけを使用する。プルリクエストは `pull_request` で起動し、[GITHUB_TOKEN の権限](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#permissions)は contents の読み取りだけに設定する。チェックアウト後に認証情報を保存しない。
- 使用するアクションは [checkout](https://github.com/actions/checkout)、[setup-dotnet](https://github.com/actions/setup-dotnet)、[setup-java](https://github.com/actions/setup-java)、[setup-node](https://github.com/actions/setup-node)。GitHub 公式のコミット SHA に固定している。更新時は提供元のリリースと照合する。
- 本番サービスと課金の秘密情報は設定しない。CI の中で配布物の公開、ストア提出、クラウドへのデプロイを行わない。
- [配布ファイルを作るワークフロー](../.github/workflows/release.yml)だけが、Android の検証用の署名鍵を使う。鍵は `main` からだけ使える環境 `release` に置き、ビルドをしないジョブで署名する。リポジトリに書き込めるのは、下書きのリリースを作る最後のジョブだけである。プルリクエストでは、その実行だけの鍵で署名し、下書きを作らない（[手順](releases.md#配布ファイルの作成)）。
- 初版作成時にローカルで YAML 構文、参照するアクション、権限、Bash の構文を確認した。最新の実行状況は [開発引き継ぎ](../HANDOFF.md) で管理する。CI が通っても実機、各同期先への実接続、性能、利用者による UI・UX 評価は別途確認する。Windows の画面セッション、Android の KVM、Apple のインストール済みシミュレータが必要な箇所は、初回実行時に環境を確認する。HTML アプリの追加後に 5 つのワークフローを実行し、すべて通った（[結果](verification.md)）。Ubuntu のジョブに加えた AppArmor の手順と HTML アプリの試験は、ランナーでも通っている。外部拡張の試験は、最初に `sanukite isolation` を実行する。隔離したプロセスを起動できないランナーでは、サンドボックス自身のメッセージがここでログに出る。Windows のランナーには WebView2 ランタイム 158.0.4370.61 が入っていた。無い場合に入れる手順は実行したことがない。ジョブで最初に WebView2 を起動するときは、ページの表示までに時間がかかる。表示までの時間を調べた 12 回の合格ジョブでは 6.0 秒から 15.7 秒で、20 秒を超えた実行が 1 回あり、当時 20 秒だった操作試験の待ち時間で失敗した。待ち時間を、アプリがランタイムの起動を待つ 30 秒より長い 60 秒にした。macOS 版の起動確認は、ホストランナーのイメージが osascript に与えているアクセシビリティの許可を使い、System Events からメニューとキーを送って、画面の要素をアクセシビリティの API で読む。SwiftUI のボタンは、System Events からは表示の文字で見つけられなかった。ボタンは説明の属性に文字を返すが、属性の一覧にその名前を載せていない。ホームフォルダーにアプリの状態を作るので、GitHub のホストランナー以外では実行を拒否する。Ubuntu のジョブの `fcitx-wayland-start` の手順は[コミット 3ecb332 の実行](https://github.com/hckaye/sanukite/actions/runs/51334890153)で、macOS 版の操作のうちシステムのファイルパネルを使う 3 つは[コミット 44047fe の実行](https://github.com/hckaye/sanukite/actions/runs/51353845602)で、初めてランナーで通った。
