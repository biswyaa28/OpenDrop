import java.io.File
import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

// Release signing credentials are never committed. `keystore.properties`
// (git-ignored) takes precedence; OPENDROP_KEYSTORE_* environment variables are
// the fallback for CI. The persistent OpenDrop signing key is the default and
// the only acceptable key: a missing file fails the release instead of silently
// producing an unsigned or debug-signed APK that cannot upgrade an install.
val keystoreProperties = Properties().apply {
    val propFile = file("../keystore.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

fun signingValue(propertyName: String, vararg envNames: String): String? =
    keystoreProperties.getProperty(propertyName)?.takeIf { it.isNotBlank() }
        ?: envNames.firstNotNullOfOrNull { name ->
            System.getenv(name)?.takeIf { value -> value.isNotBlank() }
        }

val persistentKeystore = File(System.getProperty("user.home"), "opendrop-release.keystore")
// A relative `storeFile` resolves against this project's `gen/android` directory,
// never the Gradle daemon's working directory. CI writes the decoded keystore
// there as `release.keystore`; resolving against the daemon CWD made the release
// build fail with "keystore not found" on the runner while working locally,
// where the path is absolute.
val configuredStore = signingValue("storeFile", "OPENDROP_KEYSTORE_FILE")
    ?.replace("~", System.getProperty("user.home"))
val releaseStoreFile = when {
    configuredStore == null -> persistentKeystore
    File(configuredStore).isAbsolute -> File(configuredStore)
    else -> file("../$configuredStore")
}
val releaseStorePassword = signingValue(
    "storePassword",
    "OPENDROP_KEYSTORE_PASSWORD",
    "OPENDROP_KEYSTORE_STORE_PASSWORD",
)
val releaseKeyAlias = signingValue("keyAlias", "OPENDROP_KEYSTORE_ALIAS")
val releaseKeyPassword = signingValue(
    "keyPassword",
    "OPENDROP_KEYSTORE_PASSWORD",
    "OPENDROP_KEYSTORE_KEY_PASSWORD",
)

val hasReleaseSigning = releaseStoreFile.isFile &&
    releaseStorePassword != null &&
    releaseKeyAlias != null &&
    releaseKeyPassword != null

// Only a release task needs the key. Debug builds keep working on a machine
// without it, but `assembleRelease`/`bundleRelease` must fail early instead of
// falling back to the debug key or an unsigned artifact.
val releaseRequested = gradle.startParameter.taskNames.any {
    it.contains("release", ignoreCase = true)
}
if (releaseRequested && !releaseStoreFile.isFile) {
    throw GradleException(
        "Release signing keystore not found at ${releaseStoreFile.absolutePath}. " +
            "Restore ~/opendrop-release.keystore; refusing to fall back " +
            "to the debug key.",
    )
}
if (releaseRequested && !hasReleaseSigning) {
    throw GradleException(
        "Release signing is incomplete: storePassword, keyAlias and keyPassword " +
            "must all be set in src-tauri/gen/android/keystore.properties or the " +
            "OPENDROP_KEYSTORE_* environment variables.",
    )
}

android {
    compileSdk = 37
    namespace = "com.opendrop.app"
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        applicationId = "com.opendrop.app"
        minSdk = 24
        targetSdk = 37
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
        // The release artifact is arm64-only. Declaring it here keeps a future
        // CI change from silently bundling four ABIs into a ~70 MB APK.
        ndk {
            abiFilters += listOf("arm64-v8a")
        }
    }

    signingConfigs {
        if (hasReleaseSigning) {
            create("release") {
                storeFile = releaseStoreFile
                storePassword = releaseStorePassword
                keyAlias = releaseKeyAlias
                keyPassword = releaseKeyPassword
            }
        }
    }

    buildTypes {
        getByName("debug") {
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            packaging {
                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
                jniLibs.keepDebugSymbols.add("*/armeabi-v7a/*.so")
                jniLibs.keepDebugSymbols.add("*/x86/*.so")
                jniLibs.keepDebugSymbols.add("*/x86_64/*.so")
            }
        }
        getByName("release") {
            // Explicit rather than implicit: the release must always be shrunk.
            isMinifyEnabled = true
            isShrinkResources = true
            optimization {
               enable = true
            }
            if (hasReleaseSigning) {
                signingConfig = signingConfigs.getByName("release")
            }
            proguardFiles(
                *fileTree(".") {
                  include("**/*.pro")
                  exclude("build/**")
                }.files.toTypedArray()
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    buildFeatures {
        buildConfig = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

rust {
    rootDirRel = "../../../"
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

apply(from = file("tauri.build.gradle.kts"))
