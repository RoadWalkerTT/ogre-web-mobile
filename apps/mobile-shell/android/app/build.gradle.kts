plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "org.ogrewm.mobile"
    compileSdk = 36

    defaultConfig {
        applicationId = "org.ogrewm.mobile"
        minSdk = 26
        targetSdk = 36
        versionCode = 10300
        versionName = "1.3.0"
        ndk {
            abiFilters += listOf("arm64-v8a", "armeabi-v7a")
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
    implementation(project(":ogre-sdk"))
}
