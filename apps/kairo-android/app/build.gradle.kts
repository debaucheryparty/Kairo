plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
    id("org.jetbrains.kotlin.plugin.serialization")
}

fun signingValue(name: String): String? =
    providers.gradleProperty(name).orNull?.takeIf { it.isNotBlank() }
        ?: providers.environmentVariable(name).orNull?.takeIf { it.isNotBlank() }

fun requiredSigningValue(name: String): String =
    requireNotNull(signingValue(name)) { "Set $name when using KAIRO_KEYSTORE_PATH." }

// The in-repo community keystore is a *public* certificate: its password is
// published in apps/kairo-android/signing/README.md, so it is not a secret and
// hardcoding it here leaks nothing. Invokers can still override it with a
// gradle property or environment variable. It is deliberately NOT lazily
// evaluated: Gradle configures signingConfigs for every task, so requiring an
// env var here would break `assembleDebug` too.
val COMMUNITY_KEYSTORE_PUBLIC_PASSWORD = "kairo-community-release"

fun communitySigningValue(name: String): String =
    signingValue(name) ?: COMMUNITY_KEYSTORE_PUBLIC_PASSWORD

android {
    namespace = "dev.kairo.mobile"
    compileSdk = 36

    defaultConfig {
        applicationId = "dev.kairo.os"
        minSdk = 29
        targetSdk = 35
        // Keep upgrades monotonic for installations of the previous launcher.
        versionCode = 16_00_02_01_03
        versionName = "0.2.2"

        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"

        ndk {
            abiFilters += listOf("arm64-v8a", "armeabi-v7a", "x86_64")
        }
    }

    signingConfigs {
        create("release") {
            val privateKeystore = signingValue("KAIRO_KEYSTORE_PATH")
            if (privateKeystore != null) {
                storeFile = rootProject.file(privateKeystore)
                storePassword = requiredSigningValue("KAIRO_KEYSTORE_PASSWORD")
                keyAlias = requiredSigningValue("KAIRO_KEY_ALIAS")
                keyPassword = requiredSigningValue("KAIRO_KEY_PASSWORD")
            } else {
                storeFile = file("../signing/kairo-community-release.jks")
                storePassword = communitySigningValue("KAIRO_COMMUNITY_STORE_PASSWORD")
                keyAlias = "kairo-community"
                keyPassword = communitySigningValue("KAIRO_COMMUNITY_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            signingConfig = signingConfigs.getByName("release")
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
        }
        debug {
            applicationIdSuffix = ".debug"
            versionNameSuffix = "-debug"
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlin {
        compilerOptions {
            jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
        }
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    sourceSets {
        getByName("main") {
            // The Kairo OS shell (launcher-free activities, filesystem provider and remote
            // app bridge) ships in the same APK as the gateway: it imports the app's theme
            // and core runtime, so it is compiled as part of :app rather than a separate lib.
            java.srcDir("../kairo-os/src/main/java")
            res.srcDir("../kairo-os/src/main/res")
        }
    }

    packaging {
        resources {
            excludes += "/META-INF/{AL2.0,LGPL2.1}"
        }
    }

    testOptions {
        unitTests.isReturnDefaultValues = true
    }
}

dependencies {
    implementation(project(":kairo-core"))

    val composeBom = platform("androidx.compose:compose-bom:2024.10.01")
    implementation(composeBom)
    androidTestImplementation(composeBom)

    implementation("androidx.navigation:navigation-compose:2.8.3")

    // ConnectBot terminal emulator (libvterm) backing KairoTerminalActivity.
    implementation("org.connectbot:termlib:0.1.0")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.9.0")
    testImplementation("net.java.dev.jna:jna:5.15.0")

    debugImplementation("androidx.compose.ui:ui-tooling")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
}
