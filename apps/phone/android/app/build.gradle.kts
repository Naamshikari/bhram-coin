import groovy.json.JsonSlurper

plugins {
    id("com.android.application")
    kotlin("android")
    kotlin("plugin.compose")
}

@Suppress("UNCHECKED_CAST")
val network = JsonSlurper().parse(file("$rootDir/../network.json")) as Map<String, Any>
val genesis = network["genesis"] as String
@Suppress("UNCHECKED_CAST")
val nodes = (network["nodes"] as List<String>)

android {
    namespace = "org.bhram.app"
    compileSdk = 36
    defaultConfig {
        applicationId = "org.bhram.app"
        minSdk = 31
        targetSdk = 36
        versionCode = 1
        versionName = "0.2.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
        buildConfigField("String", "GENESIS", "\"${genesis.ifEmpty { "11".repeat(32) }}\"")
        buildConfigField("String", "NODE", "\"${nodes.firstOrNull().orEmpty()}\"")
    }
    buildFeatures { compose = true; buildConfig = true }
    compileOptions { sourceCompatibility = JavaVersion.VERSION_17; targetCompatibility = JavaVersion.VERSION_17 }
    buildTypes {
        release {
            // The generated bindings are reached by name from JNA.
            isMinifyEnabled = false
            // Signed by the owner's key when he adds it; unsigned otherwise.
            System.getenv("BHRAM_KEYSTORE")?.takeIf { it.isNotEmpty() }?.let { path ->
                signingConfig = signingConfigs.create("release") {
                    storeFile = file(path); storePassword = System.getenv("BHRAM_KEYSTORE_PASSWORD")
                    keyAlias = System.getenv("BHRAM_KEY_ALIAS"); keyPassword = System.getenv("BHRAM_KEYSTORE_PASSWORD")
                }
            }
        }
    }
    packaging { resources.excludes += "/META-INF/{AL2.0,LGPL2.1}" }
    lint { abortOnError = true; warningsAsErrors = false; checkDependencies = false; textReport = true }
}
kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }

// A release without a network to belong to must not exist.
tasks.matching { it.name == "assembleRelease" || it.name == "bundleRelease" }.configureEach {
    doFirst { require(Regex("[0-9a-f]{64}").matches(genesis)) { "apps/phone/network.json has no genesis hash" } }
}

dependencies {
    implementation(project(":logic"))
    implementation("net.java.dev.jna:jna:5.17.0@aar")
    implementation(platform("androidx.compose:compose-bom:2025.10.01"))
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.activity:activity-compose:1.11.0")
    implementation("androidx.camera:camera-camera2:1.5.1")
    implementation("androidx.camera:camera-lifecycle:1.5.1")
    implementation("androidx.camera:camera-view:1.5.1")
    implementation("com.google.zxing:core:3.5.3")

    androidTestImplementation(platform("androidx.compose:compose-bom:2025.10.01"))
    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
}
