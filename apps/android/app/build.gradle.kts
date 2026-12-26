plugins {
    id("com.android.application") version "8.13.2"
    id("org.jetbrains.kotlin.android") version "2.2.21"
    id("org.jetbrains.kotlin.plugin.compose") version "2.2.21"
}

val preview = providers.gradleProperty("sanukitePreview").orNull == "true"
val nativeDirs = mapOf("release" to "jniLibs", "debug" to if (preview) "debugJniLibs" else "jniLibs")
val supportedAbis = listOf("arm64-v8a", "x86_64")

android {
    namespace = "app.sanukite"
    compileSdk = 36
    defaultConfig {
        applicationId = if (preview) "app.sanukite.preview" else "app.sanukite"
        manifestPlaceholders["appLabel"] = if (preview) "Sanukite Preview" else "Sanukite"
        minSdk = 28
        targetSdk = 36
        versionCode = if (preview) 2 else 1
        versionName = if (preview) "0.1.0-preview.2" else "0.1.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        ndk { abiFilters += supportedAbis }
        val verifyUrl = providers.gradleProperty("sanukiteBillingVerifier").orNull.orEmpty()
        require(verifyUrl.isEmpty() || verifyUrl.matches(Regex("https://[a-zA-Z0-9./_-]+")))
        buildConfigField("String", "VERIFY_URL", "\"" + verifyUrl + "\"")
        val sponsor = providers.gradleProperty("sanukiteSponsor").orNull.orEmpty()
        val report = providers.gradleProperty("sanukiteSponsorReport").orNull.orEmpty()
        require(sponsor.none { it == '"' || it == '\\' || it.isISOControl() })
        require(report.isEmpty() || report.matches(Regex("[a-zA-Z0-9._+-]+@[a-zA-Z0-9.-]+")))
        buildConfigField("String", "SPONSOR", "\"" + sponsor + "\"")
        buildConfigField("String", "SPONSOR_REPORT", "\"" + report + "\"")
    }
    sourceSets["main"].java.srcDir("../generated/kotlin")
    nativeDirs.forEach { (variant, dir) -> sourceSets[variant].jniLibs.srcDir("../generated/$dir") }
    if (preview) {
        sourceSets["main"].assets.srcDir("../generated/notices")
        buildTypes["debug"].apply {
            applicationIdSuffix = ".debug"
            manifestPlaceholders["appLabel"] = "Sanukite Debug"
            isJniDebuggable = true
        }
        packaging.jniLibs.keepDebugSymbols += "**/libsanukite.so"
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures { compose = true; buildConfig = true }
}
kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }

dependencies {
    implementation("androidx.activity:activity-compose:1.11.0")
    implementation("androidx.lifecycle:lifecycle-viewmodel-ktx:2.9.4")
    implementation("androidx.compose.material3:material3:1.4.0")
    implementation("androidx.compose.material:material-icons-core:1.7.8")
    implementation("androidx.compose.ui:ui:1.9.4")
    implementation("androidx.compose.foundation:foundation:1.9.4")
    implementation("androidx.documentfile:documentfile:1.1.0")
    implementation("androidx.core:core-ktx:1.17.0")
    implementation("com.android.billingclient:billing:8.1.0")
    implementation("com.google.android.gms:play-services-code-scanner:16.1.0")
    implementation("net.java.dev.jna:jna:5.17.0@aar")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
}

tasks.named("preBuild").configure {
    doFirst {
        for (dir in nativeDirs.values.distinct()) for (abi in supportedAbis) {
            check(rootProject.file("generated/$dir/$abi/libsanukite.so").isFile) {
                "Missing $dir for $abi. Run build-native.ps1 or build-native.sh with the requested profiles."
            }
        }
        if (preview) check(rootProject.file("generated/notices/THIRD-PARTY-NOTICES.txt").isFile) {
            "Generate the client notices with scripts/notices.ps1 before assembling the preview."
        }
    }
}
