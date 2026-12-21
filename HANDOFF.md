# Sanukite 開発引き継ぎ

2026-12-21　公式 Sync の QR ログイン、自前 Server の認証設定、Windows の長文更新を追加した。**一般配布・公式同期の販売は保留**。最初の動作確認にはコピーした Vault を使う。

[操作と画面](README.md) ｜ [実装計画](PLAN.md) ｜ [試験結果と測定条件](docs/verification.md) ｜ [合格条件](docs/clients.md) ｜ [CI](docs/ci.md)

## 直近の変更

- [Windows の標準ビルド](docs/windows.md#ビルド)を Native AOT に変更。出力先は従来の `dist/windows-x64`。手元の `-PortableLLVM` では ReadyToRun 版を作る。[同じ Windows CI での起動比較](https://github.com/hckaye/sanukite/actions/runs/50702075466/job/156453034860)は各 20 回。ReadyToRun の中央値 299 ms、p95 309 ms、索引後 123.9 MB に対し、Native AOT は 217 ms、232 ms、97.6 MB。実機での AOT 評価は未実施。
- Windows・Linux でも QR 取得中からキャンセルできるようにした。Windows の Release 版は 48 項目に合格。実際のダイアログでキャンセルした後に模擬の承認結果を返し、破棄と再ログインを確認した。
- [Android と Linux](https://github.com/hckaye/sanukite/actions/runs/50702722114)、[iPhone シミュレータと macOS](https://github.com/hckaye/sanukite/actions/runs/50702722099) で、承認後の転送に加え競合解決後の両方のファイルのバイト一致を確認した。

- Android と Apple の公式 QR ログインで現地時刻の有効期限を表示する。小さい画面でも案内をスクロールでき、キャンセル操作時に直ちに認証タスクを取り消す。モバイルと PC の[同期試験](scripts/mobile-sync.sh)に同じ行をオフラインで別々に変更するケースを追加した。「両方を保持」で解決した後のファイルをバイト単位で照合する。

- Windows 版の作成手順を[ローカルと CI で共通化](scripts/publish-windows.ps1)した。各版で同梱の Server、CLI、外部拡張ホストを検査する。[計測](docs/windows.md#ビルド)は同じ Vault で通常版と Native AOT を交互に各 20 回起動し、索引更新後の子孫プロセスも集計する。通常の起動時には計測処理を実行しない。手元の通常版で、起動した Server を含むメモリ集計と初回同期、AI・拡張の試験が通った。

- [Android 35 エミュレータと Linux](https://github.com/hckaye/sanukite/actions/runs/50699572458) で端末試験 8 件、[iPhone シミュレータと macOS](https://github.com/hckaye/sanukite/actions/runs/50698326207) で 10 件が合格。両方でアプリから Vault を開き直し、Keystore または Keychain 経由で接続情報を復元した。承認前の受信 0 件、承認後の日本語と CRLF の保持、PC 側で返信のバイト一致を確認した。共通の再現手順は [CI](docs/ci.md) と [スクリプト](scripts/mobile-sync.sh) を参照。

- [同一ノートの更新時の CI](https://github.com/hckaye/sanukite/actions/runs/50696722403) は Windows・Ubuntu・macOS の全ジョブ合格。Windows の検索から同じノートへ戻るときに Undo 履歴を維持する。長文で同期・外部変更があった場合、前後の一致部分を除いた UTF-16 範囲だけを更新する。原文と一致しなければ全文を再読込する。Vault 切替時は同じパスでも再利用しない。

- [公式 Sync](https://github.com/hckaye/sanukite/actions/runs/50650103157) も 24 件と dry-run が合格。手元では Windows 版を再発行し、Linux の Release 版と双方向 TLS 同期を再確認した。公式 Worker はブラウザ・QR に相当する 2 組の模擬トークンで同一アカウントの契約を共有し、別アカウントと区別する試験が通った。

- [自前 Server](docs/server-run.md#登録方法を選ぶ) は初回 QR のみ。`--auth qr,pin,oidc --oidc-config ./oidc.json` で併用、`--auth pin` で PIN のみにできる。DB v2 に設定を保持する。変更時は未使用の招待を無効にする。登録済み端末は個別に失効する。自前 OIDC は管理端末でログインし、UserInfo の `sub` を Vault ごとに照合して招待を発行する方式。
- [公式 Sync](docs/official-sync-run.md#公式アカウントとqrログイン) は認証基盤のブラウザログインと QR を併用できる。5 OS に QR 表示・承認待ちと自前 PIN 欄を追加。Windows の Rust 試験 34 件で PIN・登録方法の制限・Vault 別許可・認証基盤の模擬応答などが通過。Google と Apple は認証基盤への登録が必要。実アカウント、カメラ、全 OS でのキャンセルは未検証。

- Windows と Debian の CLI で同じ Server を使い、初回確認、双方向転送、競合時の両版保持、失効後の拒否を確認した。[再現手順](docs/linux.md)を参照。
- [Vault 内の HTML アプリ](docs/vault-apps.md) を P7 に追加した。現段階は設計のみ。通常の起動・Markdown 編集に WebView を導入しない。HTML・JS・CSS は既存の添付許可リストに含めず、WebView に汎用ブリッジを直接渡さない。将来は HTML を表示モードで開き、ソース切替、個別の実行許可と同一 Vault 内のノートへの版付き変更提案を扱う。
- OS 別の修正点は [検証記録](docs/verification.md) に集約した。WinUI の Native AOT には C#/WinRT のコレクション用コード生成が必要。GTK 4.14 では長文の記号を非表示にするとバイト位置を誤るため、透明表示と幅の縮小を併用する。

## 次の作業順

1. **Windows のメモリと長文表示を改善する。** 1 万件の索引更新後にアプリ単独で 161.0 MB、目標は関連プロセス合計 100 MB 以下。[追加測定](docs/measurements/windows-memory.json)で空の Vault でも 144.6 MB。件数によらない部分の優先度が高い。[Windows CI](https://github.com/hckaye/sanukite/actions/runs/50696722403/job/156436108241) では 1 万件の通常版 123.0 MB に対し Native AOT は 97.2 MB。実機での再評価を優先する。約 1 MiB の初回表示は 1,733 ms、中央の追記反映は 508 ms、同じ内容への復帰は 4.4 ms。計測用ビルドでは本文の取り込みだけで約 1.6〜1.8 秒、レイアウト更新は 0〜16 ms。描画の一括更新では大きな差がなく、採用していない。編集中の UTF-16 位置、改行、Undo、変更の競合を壊さずに改善し、同じ計測スクリプトで比較する。
2. **実際の画面と実機で操作を試す。** Windows の非表示起動は前回の中央値 478 ms、p95 533 ms に対して今回 507 ms、557 ms。中央値は今回未達。表示と日本語 IME を含む性能は未判定。Linux は実機の Wayland、キーリング、外部拡張の隔離、および分割編集時に一度出た GTK の警告を確認する。モバイルは外部フォルダーの権限失効と再接続、オフライン編集、中断復帰、競合時の下書き保持を優先する。速度と [Obsidian 利用者による操作比較](docs/ux-study.md) は両方とも必須。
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

計測は使い捨ての Vault と新規プロセス 20 回を使う。比較用に [今回の生データ](docs/measurements/windows-updates.json) を残した。Linux は [ビルドと仮想環境の手順](docs/linux.md) に従う。公式同期は Node.js 24 と pnpm で `services/sync` に移動し、`pnpm install --frozen-lockfile`、`pnpm test`、`pnpm run check` の順で試す。最後のコマンドは dry-run。

## 実装の所在と確認範囲

| 範囲 | 入口と確認状況 |
| --- | --- |
| Vault と同期 | [共通コア](crates/core)、[通信](crates/transport)、[単体 Server](crates/server)。Rust は 34 件合格。[起動・復元手順](docs/server-run.md)。自前 Server の管理者は本文を読める。 |
| ネイティブ UI | [Windows](apps/windows) は WinUI で 45 項目、[Linux](apps/linux) は Debian 12 の QEMU・Xvfb で編集と同期を確認。[Android](apps/android) はホスト JVM 18 件、APK ビルドとエミュレータ 8 件が合格。[Apple](apps/apple) は Xcode のビルドとシミュレータ 10 件が合格。 |
| 外部同期 | [接続コード](crates/providers) と [登録手順](docs/providers.md)。GitHub・Dropbox・OneDrive・Google Drive・Box は実アカウント未検証。Box は認可中継が必要。iCloud は OS のフォルダー連携が使える環境に限る。 |
| AI と拡張 | PC は AI 専用パネルで Codex・Claude Code・Gemini CLI を選ぶ。3 種の代替 CLI で 2 往復を確認。実アカウントでの許可、停止、送信は未検証。[外部 MCP](docs/clients.md) と [JavaScript 拡張](docs/plugins.md)。Windows は 2 種の外部拡張と権限取り消しを確認。 |
| 公式 Sync と広告削除 | [サービス](services/sync) は CI で 24 件と dry-run に合格。モバイルの広告削除は買い切り、同期は任意のサブスク。[課金設定](docs/billing-setup.md)、[運用・販売判定](docs/official-sync-run.md)、[収支試算表](docs/Sanukite-Sync.xlsx)。0 人・少人数を含む実費と保守時間が未確定で、全人数での黒字は未証明。 |
| 権利と配布 | [LICENSE](LICENSE) に適用範囲を記載。共通コア・PC・Server は Apache-2.0。モバイル固有コードは [ストア配布許可制の案](LICENSE-MOBILE)。権利者、損害請求の条件、依存物、プライバシー表示、署名、審査は [配布方針](docs/distribution.md) に沿って確認する。 |
