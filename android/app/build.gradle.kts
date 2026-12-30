plugins {
    id("com.android.application")
}

// Everything that a build writes goes there, next to what Cargo builds.
val output = rootProject.file("../target/android-app")
layout.buildDirectory = output.resolve("gradle")

// The version of the workspace is the only one.
val numbers: List<Int> = Regex("(?m)^version = \"(\\d+)\\.(\\d+)\\.(\\d+)\"")
    .find(rootProject.file("../Cargo.toml").readText())!!
    .groupValues.drop(1).map(String::toInt)

android {
    namespace = "app.openflashback"
    compileSdk = 36
    buildToolsVersion = "36.1.0"
    System.getenv("ANDROID_NDK_HOME")?.let { folder ->
        ndkPath = folder
        ndkVersion = Regex("Pkg.Revision *= *(.+)")
            .find(file("$folder/source.properties").readText())!!.groupValues[1].trim()
    }

    defaultConfig {
        applicationId = "app.openflashback"
        // Skia, which draws the window, needs Android 8.
        minSdk = 26
        targetSdk = 36
        versionName = numbers.joinToString(".")
        versionCode = numbers[0] * 10000 + numbers[1] * 100 + numbers[2]
    }

    buildTypes {
        debug {
            // So that a test build can be installed beside a release.
            applicationIdSuffix = ".debug"
        }
    }

    // `scripts/build-android.sh` puts the Rust library here.
    sourceSets["main"].jniLibs.directories.add(output.resolve("lib").path)
    sourceSets["main"].assets.directories.add(output.resolve("assets").path)

    // It would download more tools of Google for every release.
    lint.checkReleaseBuilds = false
}
