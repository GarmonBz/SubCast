import javax.inject.Inject
import org.gradle.process.ExecOperations

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

val ndk = "30.0.16248370"
val oldestAndroid = 26

android {
    namespace = "app.subcast"
    compileSdk = 37
    ndkVersion = ndk
    defaultConfig {
        applicationId = "app.subcast"
        minSdk = oldestAndroid
        targetSdk = 36
        versionCode = 11
        versionName = "0.1.10"
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }
    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            // For testing only. A published app needs a key of its own.
            signingConfig = signingConfigs.getByName("debug")
        }
    }
    buildFeatures { compose = true }
    sourceSets["main"].assets.srcDir("../../assets/licences/android")
    packaging { resources.excludes += "META-INF/{AL2.0,LGPL2.1}" }
}

dependencies {
    // Compose 1.13 needs the Android 37.1 platform.
    implementation(platform("androidx.compose:compose-bom:2026.09.00"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.activity:activity-compose:1.13.1")
    implementation("androidx.core:core-ktx:1.20.0")
    implementation("androidx.lifecycle:lifecycle-process:2.11.1")
    implementation("androidx.media3:media3-exoplayer:1.11.2")
    implementation("androidx.media3:media3-session:1.11.2")
    implementation("androidx.media3:media3-cast:1.11.2")
    // The cast library brings one so old that it breaks asking for permissions.
    implementation("androidx.fragment:fragment:1.8.9")
    implementation("androidx.work:work-runtime-ktx:2.12.0")
    implementation("net.java.dev.jna:jna:5.19.1@aar")
    testImplementation("junit:junit:4.13.2")
}

/** Builds `crates/subcast-mobile` for phones and the emulator. */
abstract class RustLibrary @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    @get:InputFiles @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val sources: ConfigurableFileCollection
    @get:Internal abstract val workspace: DirectoryProperty
    @get:Internal abstract val target: DirectoryProperty
    @get:Internal abstract val tools: DirectoryProperty
    @get:Input abstract val api: Property<Int>
    /** Where a test build looks for updates. An input, so that no other build reuses that library. */
    @get:Input abstract val testUpdates: Property<String>
    @get:OutputDirectory abstract val output: DirectoryProperty

    @TaskAction
    fun build() {
        val abis = mapOf("aarch64-linux-android" to "arm64-v8a", "x86_64-linux-android" to "x86_64")
        val windows = System.getProperty("os.name").startsWith("Windows")
        val host = tools.get().asFile.listFiles()!!.single { it.isDirectory }.resolve("bin")
        fun tool(name: String) = host.resolve(if (windows) "$name.exe" else name).path
        exec.exec {
            workingDir(workspace)
            environment("CARGO_TARGET_DIR", target.get().asFile.path)
            environment.remove("SUBCAST_TEST_UPDATES")
            testUpdates.get().ifEmpty { null }?.let { environment("SUBCAST_TEST_UPDATES", it) }
            // Otherwise the library names the home folder of whoever builds it. A flag cannot hold a space.
            val home = System.getProperty("user.home")
            val hide = if (' ' in home) "" else " --remap-path-prefix=$home=~"
            for (abi in abis.keys) {
                val name = abi.replace('-', '_')
                environment("CARGO_TARGET_${name.uppercase()}_LINKER", tool("clang"))
                environment("CARGO_TARGET_${name.uppercase()}_RUSTFLAGS", "-Clink-arg=--target=$abi${api.get()}$hide")
                environment("CC_$name", tool("clang"))
                environment("AR_$name", tool("llvm-ar"))
                environment("CFLAGS_$name", "--target=$abi${api.get()}")
            }
            commandLine(listOf("cargo", "build", "--locked", "--lib", "-p", "subcast-mobile", "--profile", "mobile") +
                abis.keys.flatMap { listOf("--target", it) })
        }
        for ((abi, folder) in abis) {
            target.get().asFile.resolve("$abi/mobile/libsubcast_mobile.so")
                .copyTo(output.get().asFile.resolve("$folder/libsubcast_mobile.so"), overwrite = true)
        }
    }
}

/** Writes the Kotlin side of `crates/subcast-mobile`. */
abstract class RustBindings @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    @get:InputFiles @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val sources: ConfigurableFileCollection
    @get:Internal abstract val workspace: DirectoryProperty
    @get:Internal abstract val target: DirectoryProperty
    @get:OutputDirectory abstract val output: DirectoryProperty

    @TaskAction
    fun generate() {
        val debug = target.get().asFile.resolve("debug")
        exec.exec {
            workingDir(workspace)
            environment("CARGO_TARGET_DIR", target.get().asFile.path)
            commandLine("cargo", "build", "--locked", "-p", "subcast-mobile", "--features", "bindgen")
        }
        val library = listOf("subcast_mobile.dll", "libsubcast_mobile.so", "libsubcast_mobile.dylib")
            .map(debug::resolve).first { it.exists() }
        exec.exec {
            workingDir(workspace)
            commandLine(debug.resolve("uniffi-bindgen").path, "generate", library.path, "--language", "kotlin",
                "--no-format", "--out-dir", output.get().asFile.path)
        }
    }
}

val workspaceDir = rootProject.layout.projectDirectory.dir("..")
val targetDir = file(providers.environmentVariable("CARGO_TARGET_DIR").orNull ?: "$rootDir/../target")
val rust = fileTree(workspaceDir) {
    include("Cargo.toml", "Cargo.lock", "crates/subcast-mobile/**", "crates/minuspod-core/src/**",
        "crates/minuspod-core/Cargo.toml", "crates/listening-protocol/**")
}

val rustLibrary = tasks.register<RustLibrary>("rustLibrary") {
    sources.from(rust)
    workspace = workspaceDir
    target = targetDir
    tools = androidComponents.sdkComponents.sdkDirectory.map { it.dir("ndk/$ndk/toolchains/llvm/prebuilt") }
    api = oldestAndroid
    testUpdates = providers.environmentVariable("SUBCAST_TEST_UPDATES").orElse("")
}
val rustBindings = tasks.register<RustBindings>("rustBindings") {
    sources.from(rust)
    workspace = workspaceDir
    target = targetDir
    mustRunAfter(rustLibrary)
}

androidComponents.onVariants {
    it.sources.jniLibs?.addGeneratedSourceDirectory(rustLibrary, RustLibrary::output)
    it.sources.kotlin?.addGeneratedSourceDirectory(rustBindings, RustBindings::output)
}
