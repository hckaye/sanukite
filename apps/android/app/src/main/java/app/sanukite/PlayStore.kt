package app.sanukite

import android.app.Activity
import androidx.compose.runtime.*
import com.android.billingclient.api.*
import kotlinx.coroutines.*
import org.json.JSONObject
import java.net.URI
import javax.net.ssl.HttpsURLConnection

/** Entitlement is unknown until both store query and receipt validation succeed.
 * No ads while unknown, while a purchase is pending, or after any connection error. */
data class Plan(val product: ProductDetails, val offer: String, val label: String)
class PlayStore(private val activity: Activity, private val scope: CoroutineScope, private val desk: Desk) : PurchasesUpdatedListener {
    private val cloud = desk.official
    var plans by mutableStateOf<List<Plan>>(emptyList())
        private set
    var preparing by mutableStateOf(false)
        private set
    private val productId = "sanukite_remove_ads"
    private val prefs = activity.getSharedPreferences("entitlements", 0)
    private val client by lazy {
        BillingClient.newBuilder(activity.applicationContext)
            .setListener(this)
            .enablePendingPurchases(PendingPurchasesParams.newBuilder().enableOneTimeProducts().build())
            .enableAutoServiceReconnection()
            .build()
    }
    private var product: ProductDetails? = null
    private var connecting = false
    private var generation = 0L
    var removed by mutableStateOf(prefs.getBoolean("removed", false))
        private set
    var confirmed by mutableStateOf(false)
        private set
    var message by mutableStateOf("")
    var price by mutableStateOf("")
        private set
    val enabled get() = BuildConfig.VERIFY_URL.isNotEmpty()

    fun restore() {
        if (connecting || (!enabled && !cloud.enabled)) return
        desk.checkOfficial()
        confirmed = false
        if (client.isReady) { query(); return }
        connecting = true
        client.startConnection(object : BillingClientStateListener {
            override fun onBillingSetupFinished(result: BillingResult) {
                connecting = false
                if (result.responseCode == BillingClient.BillingResponseCode.OK) query()
                else message = tr("Store unavailable.")
            }
            override fun onBillingServiceDisconnected() {
                generation++
                confirmed = false
                connecting = false
                message = tr("Check your connection and restore purchases.")
            }
        })
    }
    private fun query() {
        queryPlans()
        if (!enabled) return
        val id = ++generation
        val type = BillingClient.ProductType.INAPP
        val item = QueryProductDetailsParams.Product.newBuilder().setProductType(type).setProductId(productId).build()
        val options = QueryProductDetailsParams.newBuilder().setProductList(listOf(item)).build()
        client.queryProductDetailsAsync(options) { result, data ->
            if (result.responseCode == BillingClient.BillingResponseCode.OK && id == generation) {
                product = data.productDetailsList.singleOrNull { it.productId == productId }
                price = product?.oneTimePurchaseOfferDetails?.formattedPrice.orEmpty()
            }
        }
        client.queryPurchasesAsync(QueryPurchasesParams.newBuilder().setProductType(type).build()) { result, list ->
            if (id != generation) return@queryPurchasesAsync
            if (result.responseCode != BillingClient.BillingResponseCode.OK) {
                message = tr("Couldn’t verify purchase details.")
                return@queryPurchasesAsync
            }
            val purchase = list.firstOrNull { productId in it.products }
            if (purchase == null) { apply(false); return@queryPurchasesAsync }
            verify(purchase, id)
        }
    }

    private fun apply(value: Boolean) {
        removed = value
        prefs.edit().putBoolean("removed", value).apply()
        confirmed = true
        message = if (value) tr("Ad removal purchased") else ""
    }

    private fun verify(purchase: Purchase, id: Long) {
        confirmed = false
        if (purchase.purchaseState != Purchase.PurchaseState.PURCHASED) {
            message = tr("Purchase pending")
            return
        }
        scope.launch {
            val valid = withContext(Dispatchers.IO) {
                runCatching {
                    val connection = URI(BuildConfig.VERIFY_URL).toURL().openConnection() as HttpsURLConnection
                    try {
                        connection.apply {
                            instanceFollowRedirects = false
                            connectTimeout = 8000
                            readTimeout = 8000
                            requestMethod = "POST"
                            doOutput = true
                            setRequestProperty("Content-Type", "application/json")
                        }
                        val input = JSONObject().put("product", productId).put("package", activity.packageName)
                            .put("token", purchase.purchaseToken)
                        connection.outputStream.use { it.write(input.toString().toByteArray()) }
                        check(connection.responseCode == 200)
                        val response = connection.inputStream.bufferedReader().use { JSONObject(it.readText()) }
                        response.getBoolean("purchased") && response.getString("product") == productId
                    } finally { connection.disconnect() }
                }.getOrNull()
            }
            if (id != generation) return@launch
            if (valid != true) { message = tr("Couldn’t verify purchase. Try again later."); return@launch }
            apply(true)
            if (!purchase.isAcknowledged) {
                val params = AcknowledgePurchaseParams.newBuilder().setPurchaseToken(purchase.purchaseToken).build()
                client.acknowledgePurchase(params) {
                    if (it.responseCode != BillingClient.BillingResponseCode.OK) message = tr("Retrying store verification")
                }
            }
        }
    }
    fun purchase() {
        if (removed || !confirmed || price.isEmpty() || !client.isReady) return
        val params = BillingFlowParams.ProductDetailsParams.newBuilder().setProductDetails(product ?: return).build()
        val flow = BillingFlowParams.newBuilder().setProductDetailsParamsList(listOf(params)).build()
        confirmed = false
        generation++
        val result = client.launchBillingFlow(activity, flow)
        if (result.responseCode != BillingClient.BillingResponseCode.OK) restore()
    }
    override fun onPurchasesUpdated(result: BillingResult, purchases: MutableList<Purchase>?) {
        purchases?.firstOrNull { purchase -> purchase.products.any { it in cloud.products } }?.let {
            claim(it)
            return
        }
        val item = purchases?.firstOrNull { productId in it.products }
        if (result.responseCode == BillingClient.BillingResponseCode.OK && item != null) verify(item, ++generation)
        else restore()
    }
    fun close() {
        generation++
        if (enabled || cloud.enabled) client.endConnection()
    }

    private fun queryPlans() {
        if (cloud.products.size != 2 || cloud.seller.isEmpty()) return
        val products = cloud.products.map {
            QueryProductDetailsParams.Product.newBuilder().setProductType(BillingClient.ProductType.SUBS)
                .setProductId(it).build()
        }
        client.queryProductDetailsAsync(QueryProductDetailsParams.newBuilder().setProductList(products).build()) { result, data ->
            if (result.responseCode == BillingClient.BillingResponseCode.OK) {
                plans = data.productDetailsList.mapNotNull { product ->
                    val offer = product.subscriptionOfferDetails?.firstOrNull { it.offerId == null } ?: return@mapNotNull null
                    val price = offer.pricingPhases.pricingPhaseList.singleOrNull() ?: return@mapNotNull null
                    val period = when (price.billingPeriod) {
                        "P1M" -> tr("Monthly")
                        "P1Y" -> tr("Yearly")
                        else -> return@mapNotNull null
                    }
                    Plan(product, offer.offerToken, period + " " + price.formattedPrice)
                }
            }
        }
        if (cloud.hasSession()) restorePlans()
    }
    suspend fun subscribe(plan: Plan) {
        val account = cloud.account ?: return
        if (preparing || account.active || !client.isReady || plan !in plans) return
        preparing = true
        cloud.message = ""
        try {
            desk.reservePurchase(account.uuid)
            currentCoroutineContext().ensureActive()
            check(client.isReady && !activity.isFinishing && !activity.isDestroyed && plan in plans) {
                tr("Store status changed. Try again.")
            }
            val product = BillingFlowParams.ProductDetailsParams.newBuilder().setProductDetails(plan.product)
                .setOfferToken(plan.offer).build()
            val options = BillingFlowParams.newBuilder().setProductDetailsParamsList(listOf(product))
                .setObfuscatedAccountId(account.uuid).build()
            val result = client.launchBillingFlow(activity, options)
            if (result.responseCode == BillingClient.BillingResponseCode.OK) confirmed = false
            else cloud.message = tr("Can’t open checkout. Check your subscription.")
        } catch (cancel: CancellationException) { throw cancel }
        catch (error: IllegalStateException) { cloud.message = error.forDisplay("Can’t verify purchase eligibility.") }
        catch (_: Unauthorized) { cloud.message = tr("Sign in again.") }
        catch (_: Exception) { cloud.message = tr("Can’t verify purchase eligibility. Check your connection and subscription.") }
        finally { preparing = false }
    }
    fun restorePlans() {
        if (!client.isReady || !cloud.hasSession()) return
        client.queryPurchasesAsync(QueryPurchasesParams.newBuilder().setProductType(BillingClient.ProductType.SUBS).build()) { result, list ->
            if (result.responseCode == BillingClient.BillingResponseCode.OK) {
                list.firstOrNull { purchase -> purchase.products.any { it in cloud.products } }?.let(::claim)
            }
        }
    }
    private fun claim(purchase: Purchase) {
        if (purchase.purchaseState != Purchase.PurchaseState.PURCHASED) {
            cloud.message = tr("Purchase pending")
            return
        }
        scope.launch {
            try {
                val info = desk.claim(purchase.purchaseToken).await()
                if (!info.active || purchase.accountIdentifiers?.obfuscatedAccountId != info.uuid) {
                    cloud.message = tr("Check your subscription account.")
                    return@launch
                }
                cloud.message = ""
                // Subscription acknowledgement is part of the server-side verification.
            } catch (_: Exception) { cloud.message = tr("Sign in to restore your subscription.") }
        }
    }
}
