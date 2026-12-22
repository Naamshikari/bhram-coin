// Plain Kotlin, no Android: runs and is tested on any computer. The Rust core
// is the program itself on Android and a library of this computer in tests.
plugins { kotlin("jvm") }

val core = System.getenv("BHRAM_CORE_OUT") ?: "${rootDir}/../core/target"

kotlin { jvmToolchain(17) }
sourceSets["main"].kotlin.srcDir("$core/bindings/kotlin")

dependencies {
    // The app brings JNA's Android build, the tests the desktop one.
    compileOnly("net.java.dev.jna:jna:5.17.0")
    testImplementation("net.java.dev.jna:jna:5.17.0")
    testImplementation("junit:junit:4.13.2")
}

tasks.test {
    systemProperty("jna.library.path", "$core/debug")
    environment(System.getenv().filterKeys { it.startsWith("BHRAM_") })
    testLogging { events("passed", "failed", "skipped"); exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL }
}
