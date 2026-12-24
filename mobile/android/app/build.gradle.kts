import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

val keys = rootProject.file("keystore.properties").takeIf { it.exists() }?.let { f -> Properties().apply { f.inputStream().use(::load) } }

android {
    namespace = "org.hamsaye.app"
    compileSdk = 36
    defaultConfig {
        applicationId = "org.hamsaye.app"
        minSdk = 26
        targetSdk = 36
        versionCode = 1
        versionName = "1.0.0"
    }
    signingConfigs {
        val envStore = System.getenv("ANDROID_KEYSTORE_FILE")
        if (envStore != null) create("release") { // the GitHub workflow
            storeFile = file(envStore)
            storePassword = System.getenv("ANDROID_KEYSTORE_PASSWORD")
            keyAlias = "hamsaye"
            keyPassword = storePassword
        } else if (keys != null) create("release") {
            storeFile = rootProject.file(keys.getProperty("storeFile"))
            storePassword = keys.getProperty("storePassword")
            keyAlias = keys.getProperty("keyAlias")
            keyPassword = keys.getProperty("keyPassword")
        }
    }
    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            // without your own key the package is signed for testing, so it can still be installed
            signingConfig = signingConfigs.findByName("release") ?: signingConfigs.getByName("debug")
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    // the engine is built by build-engine.sh into src/main/jniLibs
    packaging { jniLibs { useLegacyPackaging = false } }
    lint { abortOnError = true; disable += setOf("SetJavaScriptEnabled", "OldTargetApi", "GradleDependency") }
}
kotlin { compilerOptions { jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17 } }

dependencies { implementation("androidx.core:core-ktx:1.17.0") }
