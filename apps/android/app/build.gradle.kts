import java.util.Properties

plugins {
    id("com.android.application") version "9.3.1"
    id("org.jetbrains.kotlin.plugin.compose") version "2.4.21"
}

// Release/QA jobs may use an isolated fresh build directory. Reusing an
// incrementally packaged APK can retain large expired ZIP entry gaps.
System.getenv("NEFKON_ANDROID_BUILD_DIR")?.takeIf { it.isNotBlank() }?.let {
    layout.buildDirectory.set(file(it))
}

val credentials = file(System.getenv("NEFKON_SIGNING_PROPERTIES")
    ?: System.getProperty("user.home") + "/.nefkon/signing/release.properties")
val jniOutput = layout.buildDirectory.dir("generated/jniLibs")
val nativeBuild = tasks.register<Exec>("buildNative") {
    workingDir(rootDir)
    commandLine("pwsh", "-NoProfile", "-File", "../../scripts/android/build-native.ps1", jniOutput.get().asFile)
    inputs.files(rootProject.file("../../Cargo.lock"), rootProject.file("../../Cargo.toml"),
        rootProject.file("../../scripts/android/build-native.ps1"), rootProject.file("../../crates/core"),
        rootProject.file("../../crates/android-bridge"))
    outputs.dir(jniOutput)
}
val notices = layout.buildDirectory.dir("generated/notices")
val collectNotices = tasks.register<Exec>("collectNotices") {
    val script = rootProject.file("../../scripts/common/collect-notices.ps1")
    val folder = notices.get().asFile
    inputs.files(rootProject.file("../../Cargo.lock"),script)
    outputs.dir(folder)
    doFirst { folder.mkdirs() }
    commandLine("pwsh","-NoProfile","-File",script,"-Android","-Output",folder.resolve("ThirdPartyNotices.txt"))
}
tasks.named("preBuild") { dependsOn(nativeBuild,collectNotices) }
android {
    sourceSets.getByName("main").assets.srcDir(notices.get().asFile)
    sourceSets.getByName("main").jniLibs.srcDir(jniOutput.get().asFile)
    namespace = "io.github.quentincrane.nefkon"
    compileSdk { version = release(37) { minorApiLevel = 1 } }
    ndkVersion = "28.2.13676358"
    defaultConfig {
        applicationId = namespace
        minSdk = 30
        testInstrumentationRunner = "io.github.quentincrane.nefkon.SmartMaskBenchmarkInstrumentation"
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
        targetSdk = 37
        versionCode = 48
        versionName = "1.4.37"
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
    testImplementation("junit:junit:4.13.2")
    implementation("com.microsoft.onnxruntime:onnxruntime-android:1.22.0")
    implementation(platform("androidx.compose:compose-bom:2026.11.01"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.lifecycle:lifecycle-viewmodel-ktx:2.11.1")
}
