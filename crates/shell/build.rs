fn main() {
    // Значок программы: scripts/make-icon.py. Компоновщик MSVC принимает .res как есть.
    println!("cargo:rerun-if-changed=icon.res");
    println!("cargo:rustc-link-arg-bins={}/icon.res", std::env::var("CARGO_MANIFEST_DIR").unwrap());
    // Библиотеки берём только из папки Windows: рядом с программой в «Загрузках» могла оказаться подложенная.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    for p in ["../../ui/dist/index.html", "../../data/easylist.txt", "../../data/easyprivacy.txt", "../../data/ruadlist.txt", "../../data/annoyance.txt", "../../data/ublock.txt", "../../data/scriptlets.json"] {
        println!("cargo:rerun-if-changed={p}");
        assert!(std::path::Path::new(p).exists(), "нет {p}: сначала `npm run build` в ui/ и scripts/fetch-lists.ps1");
    }
}
