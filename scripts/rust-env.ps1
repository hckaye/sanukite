# Optional local Windows build alternative to the MSVC build tools.
$bin = Get-ChildItem -Path "$PSScriptRoot/../.tools/llvm-mingw-*-ucrt-x86_64/bin" -Directory -ErrorAction Stop | Select-Object -First 1
if (-not $bin) { throw 'Extract llvm-mingw UCRT x86_64 under .tools first.' }
$env:PATH = "$($bin.FullName);$env:PATH"
$env:RUSTUP_TOOLCHAIN = "1.99.0-x86_64-pc-windows-gnullvm"
$env:CC = 'clang'
$env:AR = 'llvm-ar'
$clang = "$PSScriptRoot/../.tools/libclang/libclang-18.1.1.data/platlib/clang/native"
if (Test-Path -LiteralPath $clang) { $env:LIBCLANG_PATH = $clang }
$env:BINDGEN_EXTRA_CLANG_ARGS = "--target=x86_64-w64-windows-gnu -isystem $($bin.Parent.FullName)/x86_64-w64-mingw32/include -isystem $($bin.Parent.FullName)/lib/clang/23/include"
