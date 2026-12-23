plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    id("maven-publish")
}

android {
    namespace = "org.ogrewm.mobile.sdk"
    compileSdk = 36

    defaultConfig {
        minSdk = 26
        consumerProguardFiles("consumer-rules.pro")
        ndk {
            abiFilters += listOf("arm64-v8a", "armeabi-v7a")
        }
    }

    sourceSets {
        getByName("main") {
            jniLibs.srcDirs("../jniLibs")
        }
    }

    publishing {
        singleVariant("release") {
            withSourcesJar()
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

publishing {
    publications {
        register<MavenPublication>("release") {
            groupId = "org.ogrewm"
            artifactId = "ogre-sdk"
            version = "1.0.3"

            afterEvaluate {
                from(components["release"])
            }

            pom {
                name.set("OgreWM Android SDK")
                description.set("Cross-platform OGRE-style 3D rendering SDK powered by Rust wgpu (Vulkan / GLES) for Android.")
                url.set("https://github.com/RoadWalkerTT/ogre-web-mobile")
                licenses {
                    license {
                        name.set("MIT License")
                        url.set("https://opensource.org/licenses/MIT")
                    }
                }
                scm {
                    connection.set("scm:git:git://github.com/RoadWalkerTT/ogre-web-mobile.git")
                    developerConnection.set("scm:git:ssh://github.com/RoadWalkerTT/ogre-web-mobile.git")
                    url.set("https://github.com/RoadWalkerTT/ogre-web-mobile")
                }
            }
        }
    }
    repositories {
        maven {
            name = "GitHubPackages"
            url = uri("https://maven.pkg.github.com/RoadWalkerTT/ogre-web-mobile")
            credentials {
                username = System.getenv("GITHUB_ACTOR") ?: project.findProperty("gpr.user") as String? ?: ""
                password = System.getenv("GITHUB_TOKEN") ?: project.findProperty("gpr.key") as String? ?: ""
            }
        }
    }
}
