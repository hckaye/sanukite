# Sanukite Sync の決済検証を設定する

[料金と提供条件](official-sync.md) · [配布とストア方針](distribution.md) · [検証処理](../services/sync/src/billing.js)

開発用。外部契約、決済、デプロイは行っていない。既定の SALES は off。審査、ストアのテスト購入、復元・取消、採算と復旧の条件を満たすまで販売を有効にしない。以下の環境変数は事業者ごとに独立。秘密鍵やレシートの参照値はソース、Vault、ログに残さず、Workers の Secret に設定する。

## 共通フロー

- OIDC によるログイン後、GET /account の account を取得する。この UUID をストアの購入時に渡す。ユーザーのメールアドレスやノート本文は渡さない。
- モバイルでの新規定期購入は決済画面の直前に、同じ認証で `POST /preflight` に `{"source":"apple"}` または `{"source":"play"}` を送る。応答の `account` がログイン中の UUID、`source` が選んだストアと一致し、`reservedUntil` が現在より先の Unix ミリ秒である場合だけ購入を開始する。予約は最長 24 時間。未設定の検証鍵や販売停止は HTTP 503、満員や操作枠不足は 429、他の注文との競合は 409。失敗時は課金画面を開かない。広告削除の買い切りにはこの予約を使わない。
- 定期購入の反映は POST /subscription に source と reference を JSON で渡す。サーバーが販売元へ直接問い合わせ、登録済み商品と account が一致した権利を保存する。期限は Unix ミリ秒。販売元の障害時に自己申告の権利を付与しない。
- 既に支払った購入の復元や返金の再照合は事前予約を行わず、販売停止中も `POST /subscription` を使用する。ストアの遅延承認などで[購入人数の上限](official-sync-run.md)を超えた場合も、有効な購入を記録してから新規の受付を制限する。販売元と自社台帳にまたがる決済を単一のトランザクションにできないため、ストア設定と照合状況を運営側でも確認する。
- Apple と Google Play のアプリ内では該当ストアの購入画面を使う。直販は PC／Web 専用。Cloudflare 側でカード番号を収集しない。

## Google Play

[サービスアカウントの登録](https://developers.google.com/android-publisher/getting_started)後、必要なアプリの購入照会と確認に限って権限を付ける。PLAY_SERVICE_ACCOUNT_JSON には秘密鍵を含むサービスアカウント JSON を設定する。Play の対象パッケージは app.sanukite。テスト購入は隔離した検証環境で PLAY_ALLOW_TEST を true にした場合だけ認める。

- 買い切りの検証は PLAY_PRODUCTS_ENABLED を yes に設定し、Android の VERIFY_URL に HTTPS の /play/verify を指定する。package、product、token を渡すと [ProductPurchaseV2](https://developers.google.com/android-publisher/api-ref/rest/v3/purchases.productsv2) で sanukite_remove_ads の購入確定と返金状態を確認する。Android 側が権利付与後に確認を送る。匿名 API には入口で頻度制限を設定する。
- 定期契約は PLAY_SYNC_PRODUCTS に許可する商品 ID をカンマ区切りで指定。購入時に setObfuscatedAccountId へ account を渡す。source は play、reference は購入トークン。[subscriptionsv2.get](https://developers.google.com/android-publisher/api-ref/rest/v3/purchases.subscriptionsv2/get) で照会し、有効、支払猶予、満了前の解約を扱う。[定期購入の確認](https://developers.google.com/android-publisher/api-ref/rest/v3/purchases.subscriptions/acknowledge)待ちなら有効性とアカウントを照合してから確認する。

## App Store

APPLE_ENVIRONMENT に Sandbox または Production を指定する。APPLE_BUNDLE_ID、APPLE_ISSUER_ID、APPLE_KEY_ID、APPLE_PRIVATE_KEY（PKCS#8 PEM）、APPLE_ROOT_PEM（[Apple 公式認証局](https://www.apple.com/certificateauthority/)の対象ルート証明書）、APPLE_SYNC_PRODUCTS（許可する商品 ID のカンマ区切り）を設定する。Production では APPLE_APP_ID も必要。検証用と本番用の保存先を分離する。

StoreKit の appAccountToken に account を渡す。source は apple、reference は originalTransactionId を推奨。[Get All Subscription Statuses](https://developer.apple.com/documentation/appstoreserverapi/get-all-subscription-statuses) から最新の署名付き取引を取得し、署名、証明書チェーン、用途、署名時刻、環境、商品、アカウントを照合する。[Apple の実装](https://github.com/apple/app-store-server-library-node/blob/main/jws_verification.ts)の証明書用途を参照した。支払猶予では署名済み更新情報の猶予期限を使用する。末端と中間の証明書は、証明書に記載された Apple の OCSP 応答者（`http://ocsp.apple.com` に限る）へ失効を照会する。署名、対象の証明書、更新時刻を確認できた good の応答だけを受け入れ、次の更新時刻まで最長 1 時間使い回す。応答者に届かない間、失効または不明と返された間は、Apple の購入照会を拒否する。照会は代替の応答者と OpenSSL が作る応答で検査した。配備した Worker から平文 HTTP の応答者へ届くこと、証明書切替、実レシートの検証は提供前に確認する。

## Stripe 直販

定期価格を Stripe で事前に登録。STRIPE_MONTH_PRICE と STRIPE_YEAR_PRICE に個別の価格 ID、STRIPE_SECRET_KEY に当該環境の API 秘密鍵、STRIPE_RETURN_URL に PC／Web の HTTPS 画面（クエリ・フラグメントなし）を設定する。[Stripe Checkout](https://docs.stripe.com/api/checkout/sessions/create) と [Customer Portal](https://docs.stripe.com/api/customer_portal/sessions/create) を有効化し、アカウントごとの顧客を共有しない。

1. POST /checkout に period が month または year の JSON を送る。サーバーが人数枠を確保してから、注文ごとに固定した冪等性キーで Stripe の決済画面を作る。返された url を外部ブラウザで開く。未完了の同一周期の注文は既存の URL を返し、別周期との並行申込は拒否する。注文番号と決済 URL はアカウント専用の DB に一時保存し、ログには出さない。
2. 戻り先の checkout パラメータを source stripe の reference としてサーバーへ送る。反映後は継続照会可能な subscription ID を保存する。[契約状態](https://docs.stripe.com/api/subscriptions/object)、[支払い状況](https://docs.stripe.com/api/invoice-payment/list)、[全額返金・異議申立て](https://docs.stripe.com/api/charges/object)も確認する。対象は単一商品のカード決済。無償トライアル、複数明細、請求書払いは現行検証の対象外。
3. ブラウザーから戻らなくても、アラームで Checkout の状態を確認する。支払済みなら権利を照合し、失効や有効化前の全額返金を確認した注文は解放する。アカウント削除時は、残っている未決済の Checkout を失効させる。販売元に接続できず確認できない場合は再試行する。アカウントの削除だけで既契約が解約されることはない。
4. POST /manage は当該アカウントの購入元を照合し、支払・解約管理用 URL を返す。クライアントが任意の Stripe 顧客 ID を指定する処理はない。

## 検証

services/sync で Node.js 24 と OpenSSL 3 を使い、依存関係をインストール後に `node --test test/billing.test.js` を実行する。合成した署名、短命の試験証明書と模擬応答だけを使用する。Workers のビルド確認は `node node_modules/wrangler/bin/wrangler.js deploy --dry-run --outdir build/check` で行う。外部への公開はしない。購入元 API の上限、CPU 時間、ストアのテストアカウント、Stripe テストモードでの実取引、通知遅延と再照合は未検証。
