<div align="center">

<img src=".github/readme/banner-id.jpg" width="100%" alt="Battery Hub: Level baterai semua mouse, keyboard, headset, dan controller nirkabel di satu tempat di Windows." />

<p>
  <a href="README.md"><img src=".github/readme/lang-en.svg" height="34" alt="English" /></a>
  <a href="README.es.md"><img src=".github/readme/lang-es.svg" height="34" alt="Español" /></a>
  <a href="README.zh.md"><img src=".github/readme/lang-zh.svg" height="34" alt="简体中文" /></a>
  <a href="README.he.md"><img src=".github/readme/lang-he.svg" height="34" alt="עברית" /></a>
  <a href="README.pt.md"><img src=".github/readme/lang-pt.svg" height="34" alt="Português" /></a>
  <a href="README.ru.md"><img src=".github/readme/lang-ru.svg" height="34" alt="Русский" /></a>
  <a href="README.id.md"><img src=".github/readme/lang-id-active.svg" height="34" alt="Indonesia" /></a>
</p>

<p>
  <a href="https://github.com/battery-hub/battery-hub/releases/latest"><img src=".github/readme/download-id.svg" height="44" alt="Unduh untuk Windows" /></a>
  <a href="https://battery-hub.github.io/battery-hub/coffee.html?from=readme"><img src=".github/readme/coffee-id.svg" height="44" alt="Traktir kopi" /></a>
</p>

<p>
  <a href="https://github.com/battery-hub/battery-hub/releases/latest"><img src="https://img.shields.io/github/v/release/battery-hub/battery-hub?sort=semver" alt="Rilis terbaru" /></a>
  <a href="https://github.com/battery-hub/battery-hub/releases"><img src="https://img.shields.io/github/downloads/battery-hub/battery-hub/total" alt="Unduhan" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/battery-hub/battery-hub" alt="Lisensi" /></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%2F%2011-0078D6" alt="Platform: Windows 10/11" />
</p>

</div>

Battery Hub membaca level baterai perangkat nirkabel langsung dari receiver, kabel, dan Bluetooth, menampilkannya di satu dashboard live dan di tray sistem, serta memberi tahu sebelum baterai habis. Gratis, open source, dan berjalan sepenuhnya di PC.

<p align="center">
  <a href="#fitur">Fitur</a> •
  <a href="#instalasi">Instalasi</a> •
  <a href="#memulai">Memulai</a> •
  <a href="#perangkat-yang-didukung">Perangkat yang didukung</a> •
  <a href="#pemecahan-masalah">Pemecahan masalah</a> •
  <a href="#privasi">Privasi</a>
</p>

## Fitur

- **Semua perangkat di satu tempat**: mouse, keyboard, headset, dan controller, masing-masing dengan cincin baterai berkode warna.
- **Ikon tray**: indikator baterai live untuk tiap perangkat, di sebelah jam.
- **Riwayat dan perkiraan**: grafik 24 jam dan 7 hari, laju pemakaian, sisa waktu, dan waktu terakhir diisi daya.
- **Notifikasi baterai lemah**: notifikasi Windows pada level yang dipilih, untuk semua perangkat sekaligus atau satu per satu.
- **Tahu saat perangkat mati**: menampilkan *Tidur atau mati* alih-alih pembacaan lama.
- **Penyiapan untuk perangkat tidak dikenal**: pemindaian 30 detik menemukan level baterai perangkat yang tidak dikenali secara otomatis.
- **Tujuh bahasa**: English, Español, 简体中文, עברית, Português, Русский, dan Bahasa Indonesia.
- **Dibuat untuk Windows 11**: tema terang dan gelap, flyout tray, opsi kurangi animasi, dan pembaruan otomatis.

## Instalasi

**Windows Package Manager**

```powershell
winget install DORON177.BatteryHub
```

**Installer**

Unduh `Battery-Hub-Installer-x.y.z.exe` dari [rilis terbaru](https://github.com/battery-hub/battery-hub/releases/latest) lalu jalankan. Battery Hub dipasang untuk pengguna saat ini dan tidak memerlukan hak administrator.

> [!NOTE]
> Installer ini belum ditandatangani secara digital, jadi Windows SmartScreen mungkin menampilkan **"Windows protected your PC"**. Pilih **More info → Run anyway**. Sertifikat penandatanganan memerlukan biaya tahunan yang tidak dapat ditanggung proyek gratis ini.

> [!WARNING]
> Battery Hub hanya dipublikasikan di [github.com/battery-hub/battery-hub](https://github.com/battery-hub/battery-hub), [battery-hub.github.io/battery-hub](https://battery-hub.github.io/battery-hub/), dan winget (`DORON177.BatteryHub`). Situs lain yang memakai nama ini, seperti battery-hub.net, bukan proyek ini. Jangan mengunduh dari sana.

<details>
<summary><strong>Memverifikasi unduhan</strong></summary>
<br>

Setiap rilis dibangun dan dipublikasikan oleh [GitHub Actions](.github/workflows/release.yml) dari commit bertag, tanpa unggahan manual, dan masing-masing menyertakan `SHA256SUMS.txt`. Di folder tempat installer diunduh, jalankan:

```powershell
Get-FileHash .\Battery-Hub-Installer-*.exe -Algorithm SHA256
```

lalu bandingkan hash tersebut dengan nilai di `SHA256SUMS.txt` pada rilis yang sama. Hash yang sama juga bisa dicari di [VirusTotal](https://www.virustotal.com/gui/home/search) untuk melihat hasil pemindaian file tersebut.

</details>

## Memulai

### Menambah perangkat

Buka **Tambah perangkat**. Perangkat yang dikenali Battery Hub ditandai **Didukung**: cukup klik **Tambah**. Untuk perangkat lain, klik **Siapkan**:

1. Mulai pemindaian 30 detik.
2. Matikan lalu nyalakan perangkat selama pemindaian berjalan. Banyak perangkat nirkabel hanya melaporkan baterai saat dinyalakan.
3. Pilih nilai yang sesuai dengan level baterai saat ini.
4. Jika perangkat memakai skala berbeda, masukkan level baterai asli dan Battery Hub akan mengonversinya seterusnya.

### Dashboard

Tiap kartu menampilkan level dengan cincin hijau, kuning, atau merah, status pengisian daya, grafik ringkas riwayat, sisa waktu, dan usia pembacaan. Klik kartu untuk melihat riwayat lengkap. Dari menu ⋯, perangkat bisa diubah namanya, diganti ikonnya, atau disembunyikan, dan kartu bisa diseret untuk mengatur urutan. Perangkat tersembunyi tetap menyimpan pengaturannya, berhenti dipantau, dan bisa ditampilkan kembali kapan saja.

### Pengaturan

Bahasa, tema, kepadatan kartu, kurangi animasi, batas baterai lemah, ikon tray, jalankan saat masuk, dan interval penyegaran.

## Perangkat yang didukung

Battery Hub membaca langsung ratusan perangkat dari Logitech, Razer, SteelSeries, HyperX, Corsair, ASUS, Sony, MCHOSE, VXE, ATK, VGN, Redragon, dan banyak merek lain, ditambah controller Xbox, PlayStation, Nintendo, 8BitDo, dan Flydigi, serta perangkat Bluetooth apa pun yang melaporkan baterainya ke Windows. Sebagian besar perangkat lain bisa ditambahkan lewat **Siapkan**.

Lihat [daftar lengkap perangkat](README.md#supported-devices) (bahasa Inggris) atau di [situs web](https://battery-hub.github.io/battery-hub/). Jika ada perangkat yang bermasalah, silakan [laporkan](https://github.com/battery-hub/battery-hub/issues/new?template=device-support.yml).

## Pemecahan masalah

- **Ada yang tidak berfungsi.** Buka **Pengaturan → Bantuan** lalu tekan **Jalankan pemeriksaan**. Fitur ini menguji instalasi, PC, dan perangkat, menunjukkan sumber masalah, dan bisa membuka permintaan dukungan yang sudah terisi.
- **Ikon tidak muncul di taskbar.** Windows menyembunyikan ikon tray baru di balik panah **^**. Seret ikon Battery Hub dari sana ke taskbar, atau aktifkan di **Pengaturan → Personalisasi → Taskbar → Ikon tray sistem lainnya** di Windows.
- **Perangkat tidak dikenali.** Setelah dua pemindaian tanpa hasil atau tiga pembacaan gagal berturut-turut, tombol **Kirim laporan perangkat** akan muncul. Tombol ini membuka permintaan perangkat yang sudah terisi di GitHub untuk diperiksa dan dikirim.
- **Tidak ada yang tertangkap saat pemindaian.** Jalankan lagi lalu matikan dan nyalakan perangkat selama pemindaian berlangsung.
- **"Tidak dapat membaca baterai perangkat ini."** Sebagian perangkat memblokir permintaan baterai di drivernya dan tidak bisa dibaca.
- **MCHOSE V9 Turbo+ menampilkan "needs Python + hid module".** Headset ini dibaca lewat Python. Pasang [Python](https://www.python.org/downloads/), lalu jalankan `pip install hidapi`.
- **Log** ditulis ke `%APPDATA%\battery-hub\battery-hub.log`.

## Privasi

Battery Hub berjalan sepenuhnya di PC dan tidak mengumpulkan data apa pun. Koneksi internet hanya digunakan untuk menghubungi GitHub: memeriksa dan mengunduh pembaruan, serta memeriksa versi di **Pengaturan → Bantuan**. Laporan perangkat dan permintaan dukungan membuka formulir GitHub yang sudah terisi di browser, dan tidak ada yang dikirim sampai dikirim sendiri. Riwayat baterai dan pengaturan tetap disimpan di `%APPDATA%\battery-hub`.

## Berkontribusi

Permintaan perangkat, terjemahan, dan pull request sangat diterima. Lihat [CONTRIBUTING.md](CONTRIBUTING.md) untuk memulai, [CHANGELOG.md](CHANGELOG.md) untuk riwayat rilis, dan [SECURITY.md](SECURITY.md) untuk melaporkan masalah keamanan.

## Ucapan terima kasih

Protokol perangkat dibangun di atas proyek open source berikut, dan tiap driver menyebutkan sumbernya: [HeadsetControl](https://github.com/Sapd/HeadsetControl), [OpenRazer](https://github.com/openrazer/openrazer), [rivalcfg](https://github.com/flozz/rivalcfg), [openinzone](https://github.com/penguinwokrs/openinzone), [SDL](https://github.com/libsdl-org/SDL), [OpenLinkHub](https://github.com/jurkovic-nikola/OpenLinkHub), [HaloBattery](https://github.com/HeyOkay/HaloBattery), driver HID kernel Linux.

## Dukung proyek ini

Battery Hub gratis dan akan tetap gratis. Jika aplikasi ini pernah menyelamatkan dari mouse mati di tengah permainan, bisa [traktir kopi](https://battery-hub.github.io/battery-hub/coffee.html?from=readme). Dukungan itu membantu pengembangan dan penambahan lebih banyak perangkat.

## Lisensi

[MIT](LICENSE) © 2026 Battery Hub contributors
