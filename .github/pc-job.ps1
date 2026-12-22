# What the owner's computer should do. Each pc/** branch replaces this file.
"rustc:"; rustc --version
"cargo:"; cargo --version
cargo test --locked --release -p bhram-core -p bhram-script 2>&1 | Tee-Object results/first.txt
exit $LASTEXITCODE
