#!/bin/sh
# Compiles and tests the logic module without Gradle or Android, for machines
# that cannot reach Google's servers. Needs: KOTLINC_JAR (any jar with the
# Kotlin compiler), JARS (Kotlin standard library, JNA, JUnit 4 and Hamcrest,
# separated by ':'), and ../core/check.sh to have run.
set -eu
cd "$(dirname "$0")"
target="${CARGO_TARGET_DIR:-$PWD/../core/target}"
out="$target/kotlin-logic"; rm -rf "$out"; mkdir -p "$out"
java -Xmx900m -cp "$KOTLINC_JAR:$JARS" org.jetbrains.kotlin.cli.jvm.K2JVMCompiler -no-stdlib -no-reflect -jvm-target 17 -nowarn \
  -cp "$JARS" -d "$out" $(find "$target/bindings/kotlin" logic/src -name '*.kt')
java -ea -Djna.library.path="$target/debug" ${JNA_NATIVE:+-Djna.boot.library.path=$JNA_NATIVE} -cp "$out:$JARS" org.junit.runner.JUnitCore org.bhram.logic.LogicTest
