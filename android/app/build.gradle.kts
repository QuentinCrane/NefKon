import java.util.Properties

plugins {
    id("com.android.application") version "9.3.1"
    id("org.jetbrains.kotlin.plugin.compose") version "2.4.21"
}

val credentials = file(System.getenv("NEFKON_SIGNING_PROPERTIES")
    ?: System.getProperty("user.home") + "/.nefkon/signing/release.properties")
val jniOutput = layout.buildDirectory.dir("generated/jniLibs")
val nativeBuild = tasks.register<Exec>("buildNative") {
    workingDir(rootDir)
    commandLine("pwsh", "-NoProfile", "-File", "build-native.ps1", jniOutput.get().asFile)
    inputs.files(rootProject.file("../Cargo.lock"), rootProject.file("../Cargo.toml"),
        rootProject.file("build-native.ps1"), rootProject.file("../crates/core"),
        rootProject.file("../crates/android-bridge"))
    outputs.dir(jniOutput)
}
tasks.named("preBuild") { dependsOn(nativeBuild) }
android {
    sourceSets.getByName("main").jniLibs.srcDir(jniOutput.get().asFile)
    namespace = "io.github.quentincrane.nefkon"
    compileSdk { version = release(37) { minorApiLevel = 1 } }
    ndkVersion = "28.2.13676358"
    defaultConfig {
        applicationId = namespace
        minSdk = 30
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
        targetSdk = 37
        versionCode = 1
        versionName = "0.1.0-alpha01"
    }
    buildFeatures { compose = true }
    if (credentials.isFile) {
        val props = Properties().apply { credentials.inputStream().use { load(it) } }
        signingConfigs.create("production") {
            storeFile = file(props.getProperty("storeFile"))
            storePassword = props.getProperty("storePassword")
            keyAlias = props.getProperty("keyAlias")
            keyPassword = props.getProperty("keyPassword")
        }
        buildTypes.getByName("release").signingConfig = signingConfigs.getByName("production")
    }
    buildTypes.getByName("debug").applicationIdSuffix = ".debug"
}
dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.11.01"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.lifecycle:lifecycle-viewmodel-ktx:2.11.1")
}
