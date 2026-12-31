{
  description = "panfig Rust and Typst development shell";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  inputs.rust-overlay = {
    url = "github:oxalica/rust-overlay";
    inputs.nixpkgs.follows = "nixpkgs";
  };

  outputs =
    { nixpkgs, rust-overlay, ... }:
    {
      devShells = nixpkgs.lib.genAttrs [ "x86_64-linux" "aarch64-linux" ] (
        system:
        let
          pkgs = import nixpkgs {
            inherit system;
            overlays = [ rust-overlay.overlays.default ];
          };
        in
        {
          default = pkgs.mkShell {
            packages = [
              (pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml)
              (pkgs.callPackage ./wasm-tools.nix { })
              pkgs.typst
              (pkgs.python3.withPackages (ps: [ ps.fonttools ]))
              pkgs.git
            ];
            TYPST_FONT_PATHS = "${pkgs.dejavu_fonts}/share/fonts";
          };
        }
      );
    };
}
