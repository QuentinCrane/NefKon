pluginManagement {
    repositories { google(); mavenCentral(); gradlePluginPortal() }
}
dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        // Optional isolated, checksum-verified Maven Central cache for offline builds.
        // Ordinary builds continue to resolve the official dependency from Maven Central.
        val ortOffline = System.getenv("NEFKON_ORT_MAVEN_REPO")
        if (!ortOffline.isNullOrBlank()) {
            exclusiveContent {
                forRepository { maven { url = uri(ortOffline) } }
                filter { includeModule("com.microsoft.onnxruntime", "onnxruntime-android") }
            }
        }
        google(); mavenCentral()
    }
}
rootProject.name = "NefKon"
include(":app")
