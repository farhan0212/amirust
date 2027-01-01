# Panduan Kontribusi & Publikasi Open Source

Terima kasih sudah tertarik mengembangkan AmiRust. Proyek ini memakai Rust (workspace 9 crate), Svelte 5 + Vite, dan Tauri 2 untuk desktop.

---

## 1. Menyiapkan lingkungan

```bash
# Kebutuhan: Rust stable, Node.js 20+, npm
git clone <URL-REPO> amirust
cd amirust
cargo test --workspace
cd apps/web && npm ci && npm run build
```

Data saham bawaan ada di `data/` (Yahoo adjusted). Jangan ubah data secara tidak sengaja saat mengerjakan fitur; gunakan fixture kecil di test untuk logika.

---

## 2. Alur kerja per perubahan

1. **Ambil baseline**: `cargo test --workspace` harus hijau sebelum mulai.
2. **Tulis test yang gagal** lebih dulu untuk logika baru (angka eksak dengan toleransi `1e-6` untuk metrik/harga; eksak untuk lot/trade). Hindari test yang hanya mengecek "tidak error".
3. **Implementasi** fitur secara opt-in: field config publik baru wajib `#[serde(default)]`, default perilaku lama tidak boleh berubah.
4. **Verifikasi**:
   ```bash
   cargo test --workspace
   cd apps/web && npm run build
   ```
   Pastikan juga tidak ada warning kompilasi (`cargo build --workspace --tests` bersih).
5. **Dokumentasi**: perbarui `README.md` dan file relevan di `docs/` bila perilaku/perintah/endpoint berubah.
6. **Graphify** (bila terpasang): `graphify update .` untuk memperbarui knowledge graph di `graphify-out/`.

---

## 3. Aturan kode

- Gaya mengikuti kode sekitarnya; `cargo fmt` dan `cargo clippy --workspace` dianjurkan.
- Jangan menghapus atau melemahkan test yang ada.
- Jangan menambah dependensi crate baru tanpa alasan kuat; sebutkan di deskripsi PR.
- Jangan commit folder `target/`, `apps/web/node_modules`, `apps/web/dist`, `data/runs/` (sudah di `.gitignore`).
- File data `data/*.csv` berukuran total ±90 MB. Untuk rilis publik pertimbangkan memisahkan data ke rilis terpisah / Git LFS / unduh saat pertama jalan agar clone repo tetap ringan.
- Jangan hardcode path lokal pribadi di kode/dokumen.
- Plugin optimizer adalah kode dipercaya dan dimuat in-process; jangan menambahkan sandbox palsu atau klaim keamanan yang tidak benar.

---

## 4. Commit & Pull Request

- Commit kecil dan fokus; pesan jelas (contoh: `feat(engine): apply stop precedence`, `fix(ui): perbaiki kolom avg entry`).
- Satu PR = satu fitur/perbaikan; sertakan ringkasan perubahan, perintah verifikasi, dan hasil test.
- Untuk perubahan perilaku backtest, sertakan angka baseline sebelum/sesudah (jumlah trade, final equity) untuk membuktikan default tidak berubah.

---

## 5. Sebelum push ke GitHub (checklist open source)

- [ ] `.gitignore` sudah benar (tidak ada konflik merge; `target`, `node_modules`, `dist`, `data/runs`, `apps/desktop/src-tauri/target` diabaikan).
- [ ] Tambahkan file **`LICENSE`** sesuai lisensi pilihan Anda (mis. MIT, Apache-2.0, atau GPL-3.0). Tanpa lisensi, kode secara hukum "all rights reserved" sehingga bukan open source.
- [ ] Perbarui `README.md` (nama proyek, deskripsi, tautan dokumentasi, lisensi).
- [ ] Rapikan metadata `Cargo.toml` (authors, license, repository, description) dan `apps/web/package.json` bila perlu.
- [ ] Pastikan tidak ada rahasia/token/data pribadi yang ter-commit:
  ```bash
  git grep -nE "(api[_-]?key|secret|password|token)" -- . ':!graphify-out' ':!*.lock'
  ```
- [ ] Periksa ukuran repo: `git count-objects -vH` dan pertimbangkan data 90 MB (lihat §3).
- [ ] Siapkan `.github/workflows/ci.yml` untuk `cargo test --workspace` + `npm run build` di setiap push/PR, selain `desktop.yml` yang sudah ada.
- [ ] Tambahkan `CONTRIBUTING.md` (atau tautkan dokumen ini) dan `CODE_OF_CONDUCT.md` bila diinginkan.
- [ ] Aktifkan Issues/Discussions dan isi deskripsi repo di GitHub.
- [ ] Jangan commit `graphify-out/` jika tidak ingin riwayat AI/graf ikut terpublikasi (opsional; saat ini di-track).
- [ ] Uji clone bersih: `git clone <repo> /tmp/test && cd /tmp/test && cargo test --workspace`.

---

## 6. Melaporkan bug

Sertakan:
- Langkah reproduksi (perintah CLI / payload API / langkah UI).
- Hasil yang diharapkan vs aktual.
- Versi Rust/Node/OS dan output `cargo test --workspace` bila terkait engine.
- Untuk data: simbol, rentang tanggal, dan setelan biaya/slippage/timing.

---

## 7. Lisensi kontribusi

Dengan mengirimkan kontribusi, Anda menyetujui kontribusi tersebut dilisensikan di bawah lisensi proyek yang sama (lihat file `LICENSE` setelah ditambahkan).
