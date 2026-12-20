<div align="center">
  <img src="assets/icon/256.png" width="112" alt="CmdNemo simgesi">
  <h1>CmdNemo</h1>
  <p><strong>Komutlarını senin yerine hatırlayan terminal.</strong></p>
  <p><a href="README.md">English</a> · Türkçe</p>
</div>

![CmdNemo: solda oturumlar, ortada döşenmiş terminaller, sağda komutlar](docs/screenshots/main-tr.png)

O `docker` komutunu geçen ay da aramıştın, şimdi yine arıyorsun. CmdNemo, komutlarını
konsolun hemen yanında tutan bir Linux masaüstü terminalidir: açıklamalı, etiketli,
aranabilir ve tek tıkla çalışmaya hazır.

## Neler yapar?

- **Komutları hatırlar.** Komutu başlık, açıklama ve etiketle kaydet, bulanık aramayla bul.
  En çok kullandıkların üstte durur.
- **Boşlukları doldurtur.** Değişen yerleri `{{ad}}` diye yaz: `scp {{kaynak}} {{hedef}}`.
  CmdNemo komutu çalıştırmadan yapıştırır ve seni alanlar arasında gezdirir.
- **Geçmişi toplar.** Bütün zsh ve bash terminallerinde çalışan komutlar tek listede
  aranır; ister tüm oturumlar, ister yalnız bu oturum. Kabuk ayar dosyalarına dokunulmaz.
- **Oturumları saklar.** Her projeye, adını senin verdiğin bir oturum. Oturumu ya da programı kapatsan da sekmeler, düzen, klasörler ve
  geçmiş yerinde kalır. Çalışan programlar saklanmaz.
- **Terminalleri döşer.** Satır × sütun düzenini fareyle seç, 1×1'den 3×3'e; sekmeleri
  gözler arasında sürükle.
- **Klasörü fareyle değiştirir.** Masaüstünün kendi penceresinden klasörü seç, terminal
  oraya gitsin; uzun `cd` yolları yazma.
- **Ad verdirir.** Oturumu ya da terminali çift tıklayıp adlandır.
- **Dilini konuşur.** Türkçe ve İngilizce; Ayarlar'dan, yeniden başlatmadan değişir.
- **Yerel kalır.** Her şey bilgisayarındaki tek bir veritabanı dosyasındadır.

## Yakından bakış

### Oturumlar: her projeye bir tane

![Oturum listesi ve sağ tık menüsü](docs/screenshots/sessions-tr.png)

- Oturum, bir işin terminallerini bir arada tutar. **+** ile istediğin kadar aç.
- *Oturumu kapat* terminalleri sonlandırır ama oturum listede kalır. Yeniden açınca
  sekmeler, düzen ve klasörler yerindedir; kabuklar baştan başlar.
- Komut çalışan oturum yeşile döner; işin nerede sürdüğünü görürsün.
- Her oturumun, ortak geçmişin yanında kendi komut geçmişi de vardır.

### Düzen: satır × sütun

![Terminal düzenini kareler üzerinde seçme](docs/screenshots/layout-tr.png)

- Terminallerin sağ üstündeki ızgara düğmesine tıkla, kareler üzerinde gezinerek seç:
  yan yana 1×3, 2×2, en çok 3×3.
- Yer değiştirmek için sekmeyi ya da göz başlığını başka göze sürükle.
- Bölünmüş terminaller, bölünme simgeli tek bir sekmede toplanır. Başka sekmeye geçince o
  terminal tek başına görünür; bölünmüş sekmeye dönünce düzen bıraktığın gibidir.
- Göz başlığındaki ayırma simgesi o terminali sekmelere döndürür; bölünmüş sekmedeki simge
  hepsini döndürür.
- Sekmeyi ya da göz başlığını soldaki bir oturuma sürükleyerek terminali, içinde çalışan
  programla birlikte oraya taşı.
- Sığmayan terminaller sekmelerinde çalışmaya devam eder. Boş göz, yeni terminal açmayı
  ya da bunlardan birini oraya almayı önerir.

### Klasörler: fareyle seç

- Sekmedeki klasör simgesine tıkla, açılan pencereden klasörü seç; terminal oraya geçer.
  Adında boşluk ya da tırnak olan klasörler de sorun çıkarmaz.
- İşini bölmez: komut çalışırken klasör değiştirilmez.
- Yeni terminal, etkin terminalin klasöründe açılır. Her terminalin klasörü bir sonraki
  açılış için hatırlanır.

### Adlar: hangi terminal hangisi?

- Oturuma ya da sekmeye çift tıkla, ya da sağ tık menüsünden *Yeniden adlandır…* seç.
- Ad vermediğin terminal kendiliğinden adlanır: çalışan program ya da komut, yoksa klasör.
  Adı silersen yine buna döner.

## Diğer ekran görüntüleri

| Alanlı komut ekleme | Ayarlar |
| --- | --- |
| ![Yeni komut formu](docs/screenshots/form-tr.png) | ![Ayarlar](docs/screenshots/settings-tr.png) |

## Kurulum

CmdNemo **Linux**'ta (Wayland ve X11) çalışır, çalışan bir Vulkan sürücüsü ister.

### Hazır paket

[Releases](https://github.com/drnocam/CmdNemo/releases) sayfasından
`CmdNemo-…-linux-x86_64.tar.gz` dosyasını indir, sonra:

```sh
tar -xzf CmdNemo-*-linux-x86_64.tar.gz
cd CmdNemo-*-linux-x86_64
./install.sh
```

Program `~/.local/bin` klasörüne kurulur ve uygulama menüsüne eklenir. Root gerekmez.

### Güncelleme

Yeni sürüm çıkınca başlık çubuğunda **Güncelle** düğmesi belirir. *İndir ve kur* dersen paket
GitHub'dan indirilir, SHA-256 sağlaması doğrulanır ve programın yerine kurulur; sen yeniden
başlatana kadar terminallerin çalışmaya devam eder.

Denetim açılıştan hemen sonra, en çok günde bir kez yapılır ve GitHub'a program sürümünden
başka bilgi gönderilmez. Ayarlar'dan kapatabilir, Hakkında penceresinden istediğin an elle
denetleyebilirsin. 0.1.0 sürümünde bu özellik yoktur; ondan sonrakini bir kez elle kur.

### Kaynaktan

Rust 1.100 ya da yenisi ile `libxcb`, `libxkbcommon` ve `libxkbcommon-x11` geliştirme
dosyaları gerekir.

```sh
git clone https://github.com/drnocam/CmdNemo.git
cd CmdNemo
./install.sh          # derler, kurar, menüye ekler
cargo run --release   # ya da yalnızca dene
```

## Kullanım

**Komutlar.** Komutun üzerine gelince kartı açılır, tıklayınca kart sabitlenir. Yapıştır
simgesi komutu etkin terminale yazar, oynat simgesi ayrıca çalıştırır. Geçmişteki yer imi
simgesi komutu kayıtlılara ekler. Boşlukla başlayan komutlar geçmişe yazılmaz.

Dil değiştirmek kayıtlı komutlarını değiştirmez.

### Kısayollar

| Kısayol | İşlem |
| --- | --- |
| Ctrl+Shift+F | Komut ara |
| ↑ ↓, Enter, Ctrl+Enter, Esc | Aramada: gez, yapıştır, çalıştır, konsola dön |
| Ctrl+Shift+N | Yeni komut |
| Ctrl+Shift+Space | Doldurulacak sonraki alan |
| Ctrl+Shift+O | Yeni oturum |
| Ctrl+Shift+PageUp / PageDown | Açık oturumlar arasında geç |
| Ctrl+Shift+T / W | Terminal aç / kapat |
| Ctrl+Tab, Ctrl+Shift+Tab, Alt+1…9 | Terminal değiştir |
| Ctrl+Shift+B / E | Sol / sağ paneli aç-kapat |
| Ctrl+Shift+C / V | Kopyala / yapıştır |
| Ctrl+tık | Bağlantıyı aç |
| Ctrl+, | Ayarlar |
| Ctrl + / − / 0 | Yazı boyutu |

vim gibi fareyi kullanan programlarda sağ tık menüsü Shift+sağ tık ile açılır.

## Verilerin

Her şey `~/.local/share/CmdNemo/commands.db` dosyasındadır; başka dosya için `CMDNEMO_DB`
değişkenini kullan. Geçmişte hassas metin olabileceğinden klasörü yalnız sen okuyabilirsin.

## Geliştirme

```sh
cargo test
CMDNEMO_DB=/tmp/cmdnemo.db cargo run   # kendi verine dokunmadan dene
```

**Dil eklemek:** `locales/en.yml` dosyasını `locales/<kod>.yml` olarak kopyalayıp çevir,
dili `src/i18n.rs` içindeki `LANGUAGES` listesine ekle. Eksik metinleri `cargo test` söyler.

**Sürüm çıkarmak:** `Cargo.toml` (ve `Cargo.lock`) içindeki sürümü artırıp `main`'e gönder.
GitHub Actions sınar, derler, etiketler ve yayımlar.

## Lisans

CmdNemo, [MIT lisansı](LICENSE) ile yayımlanır.

## Teşekkür

Rust, [GPUI Kit](https://gpui-kit.com),
[alacritty_terminal](https://github.com/alacritty/alacritty) ve
[Turso](https://github.com/tursodatabase/turso) ile yazıldı. `themes/` altındaki temalar
GPUI Kit deposundan alınmıştır ([Apache-2.0](themes/LICENSE-APACHE)).
