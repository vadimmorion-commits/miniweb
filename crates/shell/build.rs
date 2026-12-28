fn main() {
    for p in ["../../ui/dist/index.html", "../../data/easylist.txt", "../../data/easyprivacy.txt", "../../data/ruadlist.txt", "../../data/annoyance.txt", "../../data/ublock.txt", "../../data/scriptlets.json"] {
        println!("cargo:rerun-if-changed={p}");
        assert!(std::path::Path::new(p).exists(), "нет {p}: сначала `npm run build` в ui/ и scripts/fetch-lists.ps1");
    }
}
