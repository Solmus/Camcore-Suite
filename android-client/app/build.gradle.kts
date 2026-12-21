import java.io.FileInputStream
import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

// Assinatura de release: procura android-client/keystore.properties ou,
// como fallback, reutiliza a keystore do servidor em android-server/.
// Se nao existir (clone limpo/CI), o release sai sem assinatura.
val keystorePropsFile = listOf(
    rootProject.file("keystore.properties"),
    rootProject.file("../android-server/keystore.properties")
).firstOrNull { it.exists() }

val keystoreProps = Properties().apply {
    if (keystorePropsFile != null && keystorePropsFile.exists()) {
        FileInputStream(keystorePropsFile).use { load(it) }
    }
}

android {
    namespace = "com.camcore.client"
    compileSdk = 34

    defaultConfig {
        applicationId = "com.camcore.client"
        minSdk = 24
        targetSdk = 34
        versionCode = 13
        versionName = "1.13"
    }

    signingConfigs {
        if (keystorePropsFile != null) {
            create("release") {
                storeFile = rootProject.file(
                    File(keystorePropsFile.parentFile, keystoreProps.getProperty("storeFile")).canonicalPath
                )
                storePassword = keystoreProps.getProperty("storePassword")
                keyAlias = keystoreProps.getProperty("keyAlias")
                keyPassword = keystoreProps.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            if (keystorePropsFile != null) {
                signingConfig = signingConfigs.getByName("release")
            }
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions {
        jvmTarget = "17"
    }
}

dependencies {
    implementation("androidx.appcompat:appcompat:1.7.0")
}
