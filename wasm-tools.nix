# the pinned nixpkgs still has Binaryen 133 and WABT 1.0.41.
{
  autoPatchelfHook,
  fetchurl,
  stdenv,
  stdenvNoCC,
}:
let
  inherit (stdenvNoCC.hostPlatform) system;
  binaryen = "version_134.a";
  wabt = "1.0.42";
  releases = {
    x86_64-linux = {
      arch = "x64";
      binaryenHash = "sha256-HTZAL4PM74L31T7VzEofVbc7Tp4UHkaTl83Nwz1G9t0=";
      wabtHash = "sha256-hIlUB6a7uA6RjzOxay+yIGAhwVC2vJ/292EmOnRasTE=";
    };
    aarch64-linux = {
      arch = "arm64";
      binaryenHash = "sha256-ne4cdzX0qv8qGL1itghxR/Sd/2bnCd5Db/p1YKIIxN8=";
      wabtHash = "sha256-p2MsHMZvcIhkQYQuz1ov+pGpjHngJgWUWEUSNK0BPqg=";
    };
  };
  inherit (releases.${system}) arch binaryenHash wabtHash;
in
stdenvNoCC.mkDerivation {
  name = "panfig-wasm-tools";
  srcs = [
    (fetchurl {
      url = "https://github.com/WebAssembly/binaryen/releases/download/${binaryen}/binaryen-${binaryen}-${system}.tar.gz";
      hash = binaryenHash;
    })
    (fetchurl {
      url = "https://github.com/WebAssembly/wabt/releases/download/${wabt}/wabt-${wabt}-linux-${arch}.tar.gz";
      hash = wabtHash;
    })
  ];
  sourceRoot = ".";
  nativeBuildInputs = [ autoPatchelfHook ];
  buildInputs = [ stdenv.cc.cc.lib ];
  installPhase = ''
    install -Dm755 -t "$out/bin" binaryen-*/bin/{wasm-merge,wasm-metadce,wasm-opt} \
      wabt-*/bin/{wasm2wat,wat2wasm,wasm-validate,wasm-objdump}
  '';
}
