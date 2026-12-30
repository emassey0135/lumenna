plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

// A watch's ABIs: many Wear OS watches run a 32-bit Android, and the emulator x86_64 on Intel
// machines and CI.
val abis = arrayOf("arm64-v8a", "armeabi-v7a", "x86_64")

// The Wear OS app: Compose for Wear OS over the same core and shared code as the phone
// (`:shared`). A standalone full peer, running Iroh itself: unlike watchOS, Wear OS allows
// sockets, so it syncs with every paired device as the phone does.
android {
    namespace = "dev.emassey0135.lumenna.wear"
    compileSdk = 37
    // Compose needs the minor release's APIs: 37.1 or later.
    compileSdkMinor = 2

    defaultConfig {
        // The phone app's identifier, as a watch app of the same app has it.
        applicationId = rootProject.extra["lumennaPackageId"] as String
        // Wear OS 3, the oldest any current watch runs.
        minSdk = 30
        targetSdk = 37
        // The workspace's, from its Cargo.toml (the root build script).
        versionCode = rootProject.extra["lumennaVersionCode"] as Int
        versionName = rootProject.extra["lumennaVersion"] as String
        resValue("string", "app_name", rootProject.extra["lumennaName"] as String)
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    // `-PapkPerAbi` makes an APK for each instead of one for all, for whoever installs by hand
    // (release.yml): the core is most of each. Google Play makes its own from the bundle.
    if (providers.gradleProperty("apkPerAbi").isPresent) {
        splits.abi {
            isEnable = true
            reset()
            include(*abis)
            isUniversalApk = false
        }
    } else {
        defaultConfig.ndk { abiFilters += abis }
    }

    buildTypes {
        release {
            // R8 shrinks and optimizes the Kotlin and Compose code and drops unused resources;
            // what the core reaches by name is kept by :shared's consumer rules.
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
        }
    }

    buildFeatures {
        compose = true
        // The app's name, from the workspace's metadata.
        resValues = true
    }
}

dependencies {
    implementation(project(":shared"))
    val bom = platform(libs.compose.bom)
    implementation(bom)
    implementation(libs.compose.ui)
    implementation(libs.wear.compose.material3)
    implementation(libs.wear.compose.foundation)
    implementation(libs.wear.compose.navigation)
    implementation(libs.wear.input)
    implementation(libs.activity.compose)
    implementation(libs.work.runtime)
    // BridgingManager: the phone's reminder notifications are not bridged here, since the
    // watch gives its own store's.
    implementation(libs.wear.phone.interactions)
    // The tile and the watch faces' complications, drawn from the core's glance (`Glance.kt`).
    implementation(libs.wear.tiles)
    implementation(libs.wear.protolayout)
    implementation(libs.wear.protolayout.material3)
    implementation(libs.wear.complications.data.source)
    // A running timer as an Ongoing Activity over its notification (`WearApplication.ongoing`).
    implementation(libs.wear.ongoing)
    // A meeting or a map opened on the phone, a watch having no browser (`Outside.kt`).
    implementation(libs.wear.remote.interactions)
    implementation(libs.androidx.core)

    androidTestImplementation(bom)
    androidTestImplementation(libs.compose.ui.test.junit4)
    androidTestImplementation(libs.compose.ui.test.junit4.accessibility)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.junit)
    androidTestImplementation(libs.espresso.core)
    debugImplementation(libs.compose.ui.test.manifest)
}
