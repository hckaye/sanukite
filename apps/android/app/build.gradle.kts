plugins {
    id("com.android.application") version "8.13.2"
    id("org.jetbrains.kotlin.android") version "2.2.21"
    id("org.jetbrains.kotlin.plugin.compose") version "2.2.21"
}

android {
    namespace = "app.sanukite"
    compileSdk = 36
    defaultConfig {
        applicationId = "app.sanukite"
        minSdk = 28
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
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
    sourceSets["main"].apply {
        java.srcDir("../generated/kotlin")
        jniLibs.srcDir("../generated/jniLibs")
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
        for (abi in listOf("arm64-v8a", "x86_64")) {
            check(rootProject.file("generated/jniLibs/$abi/libsanukite.so").isFile) {
                "Missing Rust library for $abi. Run build-native.ps1 or build-native.sh."
            }
        }
    }
}
