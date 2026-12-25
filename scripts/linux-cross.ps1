#requires -Version 7.4
# Run from a new process: pwsh -NoProfile -File scripts/linux-cross.ps1
# Requires scripts/rust-env.ps1's pinned gnullvm host, LLVM-MinGW 23 and Windows bsdtar.
# No Linux package installer, WSL, virtual machine, or administrator privileges.
[CmdletBinding()]
param([switch]$Release)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location "$PSScriptRoot/.."
if ($PWD.Path -match '\s') { throw 'Use a workspace path without whitespace for Cargo linker arguments.' }

# Debian Bookworm amd64 package names, SHA-256 and relative archive paths.
# Extract only libraries and headers. Do not run any Debian package scripts.
$packages = @'
libcairo-gobject2 5898b4c1093ff40bade7acb92affc4a5b5b76a1737cd41cfa2a09cdc2d864d4c pool/main/c/cairo/libcairo-gobject2_1.16.0-7_amd64.deb
libcairo2 927fa059f8b5791d0cd744d4e3a8c57fa872ef849ce14434dc2222ac8a076a69 pool/main/c/cairo/libcairo2_1.16.0-7_amd64.deb
libgcc-12-dev d720259380a84f2ffc6fe516eff5cbe9c8a005138e8d6a5748747ba4b3404a82 pool/main/g/gcc-12/libgcc-12-dev_12.2.0-14+deb12u1_amd64.deb
libgcc-s1 3016e62cb4b7cd8038822870601f5ed131befe942774d0f745622cc77d8a88f7 pool/main/g/gcc-12/libgcc-s1_12.2.0-14+deb12u1_amd64.deb
libgdk-pixbuf-2.0-0 19673127f2530deb7cf637c688a4e16384e6887627296e16b8169038928cadc3 pool/main/g/gdk-pixbuf/libgdk-pixbuf-2.0-0_2.42.10+dfsg-1+deb12u4_amd64.deb
libglib2.0-0 7ff85197685d89e150e342b29a59aab1beee400050ba7da73de81cd999ffee5a pool/main/g/glib2.0/libglib2.0-0_2.74.6-2+deb12u9_amd64.deb
libc6 ba4f88f73dbc3ae9055f3c20f4523bfdbaf1ad13ff95e258924f77d20b4fbedf pool/main/g/glibc/libc6_2.36-9+deb12u14_amd64.deb
libc6-dev 0218fc2befcd784c1b0c6292c0a137ce89fad054efaa579ad083bee0f2c01aae pool/main/g/glibc/libc6-dev_2.36-9+deb12u14_amd64.deb
libgraphene-1.0-0 8f5e3d4a7276163af6b681a68c75a33f21614b8f89c7934e2e25b57ec27d69da pool/main/g/graphene/libgraphene-1.0-0_1.10.8-1_amd64.deb
libgtk-4-1 96b0a9026b3416d79fe178320616535735a0d096871e0e31463c8aff2cb1880d pool/main/g/gtk4/libgtk-4-1_4.8.3+ds-2+deb12u1_amd64.deb
libgtksourceview-5-0 7b5458f401e647108e044dabbc91ed6238e2aeafb1b6d3cf08a5dcb2eba39ce2 pool/main/g/gtksourceview5/libgtksourceview-5-0_5.6.2-1_amd64.deb
libharfbuzz0b bfce132b7ee67b9c2d2166075b1936a25c8cc6866b6a049f99b8e94baa916e71 pool/main/h/harfbuzz/libharfbuzz0b_6.0.0+dfsg-3_amd64.deb
linux-libc-dev 8bb258735b9dffbb111da778ebdd024750878e435ffd9dfcadcb6762ede6b4cf pool/main/l/linux/linux-libc-dev_6.1.176-1_amd64.deb
libpango-1.0-0 851720de07441ae6bb6a7f51fc0f2edb4db7aa6f25b5bf1bf7b72dcab8947b7f pool/main/p/pango1.0/libpango-1.0-0_1.50.12+ds-1_amd64.deb
libpangocairo-1.0-0 96695f9cdd3bf346e3555cf0aa158e23a36114d6dec203b00ab4e93f1b77aab9 pool/main/p/pango1.0/libpangocairo-1.0-0_1.50.12+ds-1_amd64.deb
'@ -split '\r?\n'

function Expand-DebianSysroot {
    $dir=New-Item -ItemType Directory -Force -Path .tools/linux-cross/sysroot
    $links=@{}
    foreach($name in $args) {
     $src=[IO.File]::OpenRead("$PWD/.tools/linux-cross/$name.tar")
     $reader=[System.Formats.Tar.TarReader]::new($src)
     try {
      while($item=$reader.GetNextEntry()) {
       $path=$item.Name.TrimStart('.','/')
       if($path -notmatch '^(lib/|lib64/|usr/lib/|usr/include/)' -or $path.Contains('..')) {continue}
       $target=[IO.Path]::GetFullPath([IO.Path]::Combine($dir.FullName,$path))
       if(!$target.StartsWith($dir.FullName+'\')){throw 'bad path'}
       $parent=[IO.Path]::GetDirectoryName($target)
       switch($item.EntryType.ToString()){
         'Directory' {[void][IO.Directory]::CreateDirectory($target)}
         'RegularFile' {[void][IO.Directory]::CreateDirectory($parent); $item.ExtractToFile($target,$true)}
         'SymbolicLink' {
           $base=if($item.LinkName.StartsWith('/')){$dir.FullName}else{$parent}
           $links[$target]=[IO.Path]::GetFullPath([IO.Path]::Combine($base,$item.LinkName.TrimStart('/')))
         }
       }
      }
     } finally { $reader.Dispose();$src.Dispose() }
    }
    foreach($key in $links.Keys){
      $src=$links[$key]
      for($i=0;$i -lt 8 -and $links.ContainsKey($src);$i++){$src=$links[$src]}
      if($src.StartsWith($dir.FullName+'\') -and [IO.File]::Exists($src)){[IO.File]::Copy($src,$key,$true)}
    }
}

$work = New-Item -ItemType Directory -Force -Path .tools/linux-cross
$marker = Join-Path $work.FullName 'bookworm.manifest'
if (!(Test-Path -LiteralPath $marker) -or (Compare-Object $packages (Get-Content -LiteralPath $marker))) {
    . ./scripts/linux-packages.ps1
    Get-SanukiteDebianPackages $packages $work.FullName
    $names = $packages | ForEach-Object { $_.Split(' ')[0] }
    Expand-DebianSysroot @names
    Set-Content -LiteralPath $marker -Value $packages
}

# Isolate host C flags from the target and use the real Linux sysroot for ld.lld.
. ./scripts/rust-env.ps1
$root=("$PWD/.tools/linux-cross/sysroot").Replace('\','/')
$env:HOST_CC=$env:CC
$env:HOST_AR=$env:AR
$env:BINDGEN_EXTRA_CLANG_ARGS_x86_64_pc_windows_gnullvm=$env:BINDGEN_EXTRA_CLANG_ARGS
$env:CC=$null
$env:AR=$null
$env:BINDGEN_EXTRA_CLANG_ARGS=$null
$env:CC_x86_64_unknown_linux_gnu="clang-23"
$env:AR_x86_64_unknown_linux_gnu="llvm-ar"
$env:CFLAGS_x86_64_unknown_linux_gnu="--target=x86_64-unknown-linux-gnu --sysroot=$root"
$env:BINDGEN_EXTRA_CLANG_ARGS_x86_64_unknown_linux_gnu=$env:CFLAGS_x86_64_unknown_linux_gnu
$env:CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER="clang-23"
$env:CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-Clink-arg=--target=x86_64-unknown-linux-gnu -Clink-arg=-fuse-ld=lld -Clink-arg=--sysroot=$root -Clink-arg=--rtlib=libgcc --remap-path-prefix=$PWD=."
# The GTK project has its own lockfile. Since the Rust bridge also builds
# a cdylib, its Cargo artifact has no disambiguating filename hash. Sharing
# a target directory can make either project link the other one's rlib.
$workspaceTarget="$PWD/.tools/linux-cross/workspace"
$gtkTarget="$PWD/.tools/linux-cross/target"
$env:CARGO_PROFILE_DEV_DEBUG ??= '1'
$env:CARGO_INCREMENTAL='0'

# Map system-deps lookups directly to the SONAMEs in our pinned Linux sysroot.
$gtkLib="$root/usr/lib/x86_64-linux-gnu"
$names=@{
 GLIB_2_0='glib-2.0';GIO_2_0='gio-2.0';GOBJECT_2_0='gobject-2.0'
 GDK_PIXBUF_2_0='gdk_pixbuf-2.0';GRAPHENE_GOBJECT_1_0='graphene-1.0'
 CAIRO='cairo';CAIRO_GOBJECT='cairo-gobject';PANGO='pango-1.0'
 GTK4='gtk-4';GTKSOURCEVIEW_5='gtksourceview-5'
}
foreach ($item in $names.GetEnumerator()) {
 $lib=$item.Value
 $file=Get-ChildItem "$gtkLib/lib$lib.so.*" -File | Sort-Object Name | Select-Object -First 1
 if (!$file) {throw "Missing $lib"}
 Copy-Item -LiteralPath $file.FullName -Destination "$gtkLib/lib$lib.so" -Force
 [Environment]::SetEnvironmentVariable("SYSTEM_DEPS_$($item.Key)_LIB",$lib)
 [Environment]::SetEnvironmentVariable("SYSTEM_DEPS_$($item.Key)_SEARCH_NATIVE",$gtkLib)
 [Environment]::SetEnvironmentVariable("SYSTEM_DEPS_$($item.Key)_NO_PKG_CONFIG","1")
}

$target = 'x86_64-unknown-linux-gnu'
if ((rustup target list --installed) -notcontains $target) { rustup target add $target }
$flags = @('--locked','--target',$target)
$profile = 'debug'
if ($Release) { $flags += '--release'; $profile = 'release' }
cargo build @flags --target-dir $workspaceTarget -p sanukite-server --bin sanukite-server
cargo build @flags --target-dir $workspaceTarget -p sanukite --bin sanukite --bin sanukite-plugin
cargo build @flags --target-dir $gtkTarget --manifest-path apps/linux/Cargo.toml
$dest = New-Item -ItemType Directory -Force -Path dist/linux-x64
Set-Content -LiteralPath "$($dest.FullName)/.cargo-profile" -Value 'incomplete'
foreach ($program in 'sanukite-server','sanukite','sanukite-plugin','sanukite-desktop') {
    $base = if ($program -eq 'sanukite-desktop') { $gtkTarget } else { $workspaceTarget }
    $file = "$base/$target/$profile/$program"
    $headers = llvm-objdump -p $file
    if (!($headers -match 'file format elf64-x86-64')) {throw "Not an x86_64 ELF: $program"}
    $headers | Select-String 'file format|NEEDED'
    Copy-Item -LiteralPath $file -Destination $dest.FullName -Force
}
Write-Host "Copied $profile builds to dist/linux-x64. Run chmod +x sanukite* on Linux before use."
Set-Content -LiteralPath "$($dest.FullName)/.cargo-profile" -Value $profile
