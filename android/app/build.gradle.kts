plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

// The Rust workspace is the repository root, one level up.
val repoRoot: File = rootProject.projectDir.parentFile
val rustJniLibs = layout.buildDirectory.dir("rustJniLibs")
val uniffiKotlin = layout.buildDirectory.dir("generated/uniffi")
val abis = listOf("arm64-v8a", "armeabi-v7a", "x86_64")
// The Android shell has its own Rust toolchain; a separate target dir stops it and the desktop
// shell rebuilding each other's output.
val cargoTarget: File = repoRoot.resolve("target/android")

android {
    namespace = "io.github.michaelmassoni.bloodline"
    compileSdk {
        version = release(37) { minorApiLevel = 1 }
    }
    // Keep in step with the flake's Android shell (flake.nix).
    ndkVersion = "29.0.14206865"
    buildToolsVersion = "37.0.0"

    defaultConfig {
        applicationId = "io.github.michaelmassoni.Bloodline"
        minSdk = 29
        targetSdk = 37
        versionCode = 4
        versionName = "0.2.2"
        ndk { abiFilters += abis }
    }

    // Release signing comes from the environment, so the key never touches the repository:
    //   BLOODLINE_KEYSTORE_FILE      path to the PKCS12 keystore
    //   BLOODLINE_KEYSTORE_PASSWORD  its password (also the key's)
    //   BLOODLINE_KEY_ALIAS          the key's alias
    // Without them a release build is left unsigned (as F-Droid builds it).
    val keystore = System.getenv("BLOODLINE_KEYSTORE_FILE")
    if (keystore != null) {
        signingConfigs.create("release") {
            storeFile = file(keystore)
            storePassword = requireNotNull(System.getenv("BLOODLINE_KEYSTORE_PASSWORD")) {
                "BLOODLINE_KEYSTORE_FILE is set but BLOODLINE_KEYSTORE_PASSWORD is not"
            }
            keyAlias = requireNotNull(System.getenv("BLOODLINE_KEY_ALIAS")) {
                "BLOODLINE_KEYSTORE_FILE is set but BLOODLINE_KEY_ALIAS is not"
            }
            keyPassword = storePassword
        }
    }

    buildTypes {
        release {
            signingConfigs.findByName("release")?.let { signingConfig = it }
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures { compose = true }

    sourceSets.getByName("main") {
        // Built by the cargoBuild and uniffiBindings tasks below, before every build.
        jniLibs.directories.add("build/rustJniLibs")
        kotlin.directories.add("build/generated/uniffi")
    }

    // Reproducible builds for F-Droid: no build-time metadata in the APK.
    dependenciesInfo {
        includeInApk = false
        includeInBundle = false
    }
}

kotlin {
    compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) }
}

// ---- The Rust core ----------------------------------------------------------------------------

val rustSources = files(
    repoRoot.resolve("Cargo.toml"),
    repoRoot.resolve("Cargo.lock"),
    repoRoot.resolve("core/Cargo.toml"),
    repoRoot.resolve("core/src"),
    repoRoot.resolve("ffi/Cargo.toml"),
    repoRoot.resolve("ffi/uniffi.toml"),
    repoRoot.resolve("ffi/src"),
)

// libbloodline_ffi.so for each ABI, built with cargo-ndk (from the flake's Android shell).
val cargoBuild = tasks.register<Exec>("cargoBuild") {
    inputs.files(rustSources)
    outputs.dir(rustJniLibs)
    workingDir = repoRoot
    environment("CARGO_TARGET_DIR", cargoTarget.path)
    commandLine(
        buildList {
            addAll(listOf("cargo", "ndk", "--platform", "29"))
            abis.forEach { addAll(listOf("-t", it)) }
            addAll(listOf("-o", rustJniLibs.get().asFile.path, "build", "-p", "bloodline-ffi", "--release"))
        },
    )
}

// Kotlin bindings, generated from the built library's metadata.
val uniffiBindings = tasks.register<Exec>("uniffiBindings") {
    dependsOn(cargoBuild)
    inputs.files(rustSources)
    outputs.dir(uniffiKotlin)
    workingDir = repoRoot
    environment("CARGO_TARGET_DIR", cargoTarget.path)
    commandLine(
        "cargo", "run", "--quiet", "-p", "bloodline-ffi", "--bin", "uniffi-bindgen", "--",
        "generate", "--library", rustJniLibs.get().file("arm64-v8a/libbloodline_ffi.so").asFile.path,
        "--language", "kotlin", "--no-format", "--out-dir", uniffiKotlin.get().asFile.path,
    )
}

tasks.named("preBuild") { dependsOn(uniffiBindings) }

dependencies {
    val composeBom = platform(libs.androidx.compose.bom)
    implementation(composeBom)
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.compose.foundation)
    implementation(libs.androidx.compose.material3)
    implementation(libs.androidx.compose.material.icons.core)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    // UniFFI's Kotlin bindings load the library through JNA (Apache-2.0).
    implementation("${libs.jna.get()}@aar")
}
