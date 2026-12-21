# Sanukite 開発引き継ぎ

2026-12-21　Server の端末登録設定、公式 QR ログインの操作、Windows の標準ビルドを更新した。**一般配布・公式同期の販売は保留**。最初の動作確認にはコピーした Vault を使う。

[操作と画面](README.md) ｜ [実装計画](PLAN.md) ｜ [試験結果と測定条件](docs/verification.md) ｜ [合格条件](docs/clients.md) ｜ [CI](docs/ci.md)

## 直近の変更

- [拡張の動作試験](docs/ci.md)を 5 OS に広げた。Windows の手元では日本語・絵文字を含むノートで変換後の全文と権限の取り消しを確認した。計測値は [検証記録](docs/verification.md#javascript-コマンドの初回実行) を参照。

- [単体 Server の作成](docs/server-run.md#ソースからビルド)は PowerShell 7.4 以降で `./scripts/package-server.ps1 -Build`。Windows x64 と Linux x64 の単体アーカイブを手元で作成した。実行ファイル 1 個、手順書とライセンスだけを含み、Server のデータや設定は収録しない。Windows は起動を確認した。3 OS × 2 CPU の [CI](.github/workflows/server.yml) は署名や配布を行わない。

- 自前 Server の招待は、5 OS で接続前に HTTPS の接続先を表示する。共通の [inspectInvite](docs/bridge.md) は通信せず、招待を消費しない。招待の変更で PIN 欄を空にする。Windows、Android エミュレータ、iPhone シミュレータで表示用の URL と登録先が一致した。`--auth qr,pin` と `pair --method pin` の組み合わせでは PIN を含まない招待 QR も表示できる。全員に PIN を必須にする場合は `--auth pin` を使う。

- [自前 Server](docs/server-run.md#登録方法を選ぶ) は初期設定で QR を使う。`--auth qr,pin,oidc --oidc-config ./oidc.json` で 3 方式を併用できる。`--auth pin` の初回は対話端末でそのまま PIN を設定できる。OIDC は管理端末でログインし、UserInfo の `sub` を Vault ごとに照合して使い切りの招待を発行する。
- `--auth closed` を指定して再起動すると新規登録が止まる。設定を DB に保存し、変更すると未使用の招待が失効する。登録済みの端末は引き続き同期でき、`revoke` で個別に失効できる。Windows で対話入力、登録停止後の招待発行拒否、TLS での既存端末の接続を確認した。
- [公式 Sync](docs/official-sync-run.md#公式アカウントとqrログイン) はブラウザと QR で同じ認証基盤を使う。5 OS で QR の取得中からキャンセルでき、端末の現地時刻で有効期限を表示する。WinUI の実際のダイアログでキャンセル後に模擬の承認を返し、破棄と再ログインを確認した。[公式 Worker の CI](https://github.com/hckaye/sanukite/actions/runs/50650103157) は 24 件と dry-run が合格。Google・Apple の実アカウントとカメラは未検証。
- [Linux と Android 35](https://github.com/hckaye/sanukite/actions/runs/50769620085)、[macOS と iPhone](https://github.com/hckaye/sanukite/actions/runs/50769620056) は仮想端末で双方向 TLS 同期が合格。Keystore・Keychain で再接続し、承認前の受信 0 件、競合時の「両方を保持」、解決後の両方のファイルのバイト一致を確認した。[再現手順](docs/ci.md)。
- [Windows 標準ビルド](docs/windows.md#ビルド)を Native AOT に変更。出力先は `dist/windows-x64`。手元は MSVC のリンク用ライブラリがないため `-PortableLLVM` で ReadyToRun 版を作った。[PC の CI](https://github.com/hckaye/sanukite/actions/runs/50771006517) は Windows・Ubuntu・macOS の全ジョブ合格。[直近の交互計測](docs/verification.md#windows-の発行形式による違い)で起動中央値は ReadyToRun 366 ms、Native AOT 267 ms。索引後のメモリはそれぞれ 123.1 MB、95.9 MB。手元の Windows 11 と異なる環境である点に注意。
- Windows は同じノート内の検索から戻っても Undo が効く。外部変更を含む長文の更新では、前後の一致部分を除いた UTF-16 範囲を更新して原文と照合する。Vault 切替時は同じパスでも再利用しない。Windows と Debian の CLI は[競合・失効も含めた往復試験](docs/linux.md)が通った。
- [Vault 内の HTML アプリ](docs/vault-apps.md) を P7 に追加した。現段階は設計のみ。通常の起動・Markdown 編集に WebView を導入しない。HTML・JS・CSS は既存の添付許可リストに含めず、WebView に汎用ブリッジを直接渡さない。将来は HTML を表示モードで開き、ソース切替、個別の実行許可と同一 Vault 内のノートへの版付き変更提案を扱う。
- OS 別の修正点は [検証記録](docs/verification.md) に集約した。WinUI の Native AOT には C#/WinRT のコレクション用コード生成が必要。GTK 4.14 では長文の記号を非表示にするとバイト位置を誤るため、透明表示と幅の縮小を併用する。

## 次の作業順

1. **Windows 実機で Native AOT のメモリ、起動と長文編集を確認する。** 手元の ReadyToRun 版は [1 万件の索引後で関連プロセス合計 160.4 MB](docs/measurements/windows-processes.json)。目標は 100 MB 以下。約 1 MiB の初回表示は 1,702 ms、中央の追記反映は 505 ms、同じ内容への復帰は 4.9 ms。試作で原文照合は約 7 ms、時間の大半は WinUI の本文取り込みと挿入にかかった。範囲を隣の文字まで広げた置換は効果がなく採用していない。
2. **画面表示、入力、復帰を実機で試す。** 手元の Windows 11 で非表示起動の中央値は 497 ms、p95 は 521 ms。画面表示と日本語 IME を含む性能は未判定。Linux は実機の Wayland、キーリング、外部拡張の隔離、および分割編集時に一度出た GTK の警告を確認する。モバイルは外部フォルダーの権限失効と再接続、オフライン編集、中断復帰、競合時の下書き保持を優先する。速度と [Obsidian 利用者による操作比較](docs/ux-study.md) は両方とも必須。
3. **異なる OS で同じ Server に接続する。** 試験用 LAN で Windows・Linux から始め、iOS・Android を加える。端末ごとに招待を再発行し、確認前の転送 0 件、承認後の本文と添付、切断中の同時編集、再接続、競合コピー、失効を照合する。Windows と Debian、Linux と Android、macOS と iOS のペアごとのループバック試験は通過。物理端末の同時接続と実際の LAN は未確認。
4. **外部サービスと配布条件を確認する。** 下記の登録、実課金環境の試験、運用費の確定、配布前レビューが済むまで販売を有効化しない。審査、アプリの公開、公式サービスのデプロイは行っていない。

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
| Vault と同期 | [共通コア](crates/core)、[通信](crates/transport)、[単体 Server](crates/server)。Rust は 35 件合格。[起動・復元手順](docs/server-run.md)。自前 Server の管理者は本文を読める。 |
| ネイティブ UI | [Windows](apps/windows) は WinUI で 49 項目、[Linux](apps/linux) は Debian 12 の QEMU・Xvfb で編集と同期を確認。[Android](apps/android) はホスト JVM 18 件、APK ビルドとエミュレータ 8 件が合格。[Apple](apps/apple) は Xcode のビルドとシミュレータ 10 件が合格。 |
| 外部同期 | [接続コード](crates/providers) と [登録手順](docs/providers.md)。GitHub・Dropbox・OneDrive・Google Drive・Box は実アカウント未検証。Box は認可中継が必要。iCloud は OS のフォルダー連携が使える環境に限る。 |
| AI と拡張 | PC は AI 専用パネルで Codex・Claude Code・Gemini CLI を選ぶ。3 種の代替 CLI で 2 往復を確認。実アカウントでの許可、停止、送信は未検証。[外部 MCP](docs/clients.md) と [JavaScript 拡張](docs/plugins.md)。Windows は 2 種の外部拡張と権限取り消しを確認。 |
| 公式 Sync と広告削除 | [サービス](services/sync) は CI で 24 件と dry-run に合格。モバイルの広告削除は買い切り、同期は任意のサブスク。[課金設定](docs/billing-setup.md)、[運用・販売判定](docs/official-sync-run.md)、[収支試算表](docs/Sanukite-Sync.xlsx)。0 人・少人数を含む実費と保守時間が未確定で、全人数での黒字は未証明。 |
| 権利と配布 | [LICENSE](LICENSE) に適用範囲を記載。共通コア・PC・Server は Apache-2.0。モバイル固有コードは [ストア配布許可制の案](LICENSE-MOBILE)。権利者、損害請求の条件、依存物、プライバシー表示、署名、審査は [配布方針](docs/distribution.md) に沿って確認する。 |
