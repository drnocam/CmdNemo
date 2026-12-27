<div align="center">
  <img src="assets/icon/256.png" width="112" alt="CmdNemo simgesi">
  <h1>CmdNemo</h1>
  <p><strong>Kaldığın yeri hatırlayan terminal: komutların, oturumların, klasörlerin ve notların.</strong></p>
  <p><a href="README.md">English</a> · Türkçe</p>
</div>

![CmdNemo: solda oturumlar, ortada döşenmiş terminaller, sağda komutlar, notlar ve yapay zekâ](docs/screenshots/main-tr.png)

O `docker` komutunu geçen ay da aramıştın, şimdi yine arıyorsun. CmdNemo, komutlarını
konsolun hemen yanında tutan bir Linux masaüstü terminalidir: açıklamalı, etiketli,
aranabilir ve tek tıkla çalışmaya hazır. Çalıştığın yeri de saklar: oturumu, terminallerini,
klasörlerini ve orada en son ne çalıştırdığını.

**Birden çok yapay zekâ ajanıyla mı çalışıyorsun?** Claude Code, Codex ya da terminalde çalışan
başka bir ajanı yan yana aç. Her projenin kendi oturumu olur, en çok dokuz terminali aynı anda
görürsün, ajan seni bekleyince haberin olur. [Ayrıntısı aşağıda.](#ajanlar-yan-yana-çalıştır)

![47 saniyelik tanıtım: kayıtlı komutu çalıştırma, komut oluşturma, pencereyi bölme, oturumu yeniden açma, geciken işi işaretleme ve notu düzenleme](docs/demo.gif)

[Daha net video olarak izle (MP4, 47 saniye, İngilizce)](docs/demo.mp4)

## Neleri hatırlar?

| | |
| --- | --- |
| **Komutlar** | Başlık, açıklama ve etiketle kayıtlı; her kart, ondan çalıştırdığın ya da kopyaladığın son 10 komutu tutar. |
| **Oturumlar** | Her projeye bir tane: adı, sekmeleri ve terminal düzeni. |
| **Klasörler ve son komutlar** | Her terminalin bulunduğu klasör ve orada kullanılan son komut. İkisini de görmek için sekmenin üzerine gel. Komut yalnız gösterilir, kendiliğinden yeniden çalıştırılmaz. |
| **Geçmiş** | Buradaki zsh ve bash terminallerinde çalışan bütün komutlar; ister tüm oturumlar, ister yalnız bu oturum. |
| **Notlar** | Metin notları ve hedef tarihli yapılacaklar listeleri; tüm oturumlar için ya da bir oturuma bağlı. |

Oturumu ya da programı kapatsan da hepsi yerinde kalır.

## Neler yapar?

- **Komutları hatırlar.** Komutu başlık, açıklama ve etiketle kaydet, bulanık aramayla bul.
  En çok kullandıkların üstte durur.
- **Komutu senin için kurar.** Komut oluşturucuda seçenekleri işaretle, komut karşında
  oluşsun; bayrakları ezberleme. [Ayrıntısı aşağıda.](#komut-oluşturucu-bayrak-ezberleme)
- **Man sayfasını okur.** Bir komutun man sayfasından ya da `--help` çıktısından, seçenekleri
  hazır bir oluşturucu çıkarır.
- **Hazır komutlarla gelir.** `git`, `docker`, `journalctl`, `rsync`, `pacman` ve başkaları
  için 76 kartta 235 açıklamalı komut, Türkçe ve İngilizce.
- **Boşlukları doldurtur.** Değişen yerleri `{{ad}}` diye yaz: `scp {{kaynak}} {{hedef}}`.
  CmdNemo komutu çalıştırmadan yapıştırır ve seni alanlar arasında gezdirir.
- **Geçmişi toplar.** Bütün zsh ve bash terminallerinde çalışan komutlar tek listede
  aranır; ister tüm oturumlar, ister yalnız bu oturum. En çok ya da son
  kullanılana göre sırala; seçimin hatırlanır. Kabuk ayar dosyalarına dokunulmaz.
- **Oturumları saklar.** Her projeye, adını senin verdiğin bir oturum. Oturumu ya da programı kapatsan da sekmeler, düzen, klasörler ve
  geçmiş yerinde kalır. Çalışan programlar saklanmaz.
- **Not tutar.** Komutlarının yanında metin ve yapılacaklar listeleri; geciken maddeler
  vurgulanır, sayıları başlık çubuğundaki zilde görünür. Notları istediğin sıraya koy, bitenleri arşive kaldır. [Ayrıntısı aşağıda.](#notlar-metin-ve-yapılacaklar)
- **Terminalleri döşer.** Satır × sütun düzenini fareyle seç, 1×1'den 3×3'e; sekmeleri
  gözler arasında sürükle.
- **Çıktıda arar.** Terminallerin üstündeki büyüteç, yukarı kaymış satırlar dahil bulunduğun
  terminalde arar. Başlık çubuğundaki ise açık oturumların bütün terminallerinde arar; bir
  satırı seçince oraya gidersin.
- **Çıktıdaki dosyaları açar.** Dosya yoluna Ctrl+tıkla, menüden dosyayı ya da
  klasörünü aç. Resimler uygulama içinde açılır.
- **Bitince haber verir.** Sen başka yerdeyken biten komutun sekmesinde ve oturumunda bir nokta
  çıkar. Komut 10 saniyeden uzun sürdüyse bildirim de gelir: pencere öndeyse sağ altta, arkadaysa
  masaüstünde. Tıklayınca o terminale gidersin. Bildirim ve sesi Ayarlar'dan kapatılabilir.
- **Bekleyen ajanı gösterir.** Bakmadığın terminaldeki ajan zil çalınca sekmesinde ve oturumunda sarı
  nokta çıkar ve bildirim gelir. [Ayrıntısı aşağıda.](#ajanlar-yan-yana-çalıştır)
- **Kaçan bildirimi saklar.** Başlık çubuğundaki gelen kutusu simgesi son 100 bildirimi saati ve
  oturumuyla gösterir; program kapanınca liste silinir.
- **Klasörü fareyle değiştirir.** Masaüstünün kendi penceresinden klasörü seç, terminal
  oraya gitsin; uzun `cd` yolları yazma.
- **Ad verdirir.** Oturumu ya da terminali çift tıklayıp adlandır.
- **Temasını seçtirir.** Tokyo Night, Catppuccin, Gruvbox ve Ayu ailelerinden açık ve koyu
  temalar; terminalin teması arayüzünkinden ayrı olabilir.
- **Dilini konuşur.** Türkçe ve İngilizce; Ayarlar'dan, yeniden başlatmadan değişir.
- **Yedekler ve geri yükler.** Her şeyi ya da paylaşmak için yalnız komutları tek dosyaya kaydet,
  istediğin bilgisayarda geri yükle.
- **Şifrelerini saklar.** Kendi parolanla açılan şifreli kasadan şifreyi tek tıkla terminale
  yapıştır. [Ayrıntısı aşağıda.](#şifrelerim-kilitli-kasa)
- **Yapay zekâya sorar.** Ne yapmak istediğini yaz, komutları kart olarak al. Claude, OpenAI,
  Ollama, OpenRouter ya da uyumlu başka bir hizmet. [Ayrıntısı aşağıda.](#yapay-zekâ-komutu-tarif-et)
- **Yerel kalır.** Her şey bilgisayarındaki tek bir veritabanı dosyasındadır. Yalnız yapay zekâya
  sorduğun sorular seçtiğin hizmete gider; hizmet seçmezsen hiçbir şey gitmez.

## Yakından bakış

### Komut oluşturucu: bayrak ezberleme

Listeden bir komut kartına tıkla; üç sekme açılır:

- **Hazır kalıplar:** kartın hazır ve senin kaydettiğin komutları, açıklamalarıyla.
- **Oluşturucu:** seçenekleri tıklayarak kur. Her seçeneğin ne yaptığı yazar, birlikte
  olmayacak seçenekler nedeniyle birlikte kapanır, tehlikeli seçimlerde uyarı çıkar.
  Sonucu çalıştır, terminale kopyala ya da yeni kalıp olarak kaydet.
- **Son komutlar:** o karttan çalıştırdığın ya da kopyaladığın son 10 komut.

Ayrıca:

- **Zincir:** komutları düğüm düğüm `|`, `&&`, `||` ve `;` ile bağla. Girdiyi dosyadan al,
  çıktıyı ve hataları dosyaya yaz, ekle ya da yok say; gerekiyorsa `sudo tee` önerilir.
- **Man sayfasından ekle:** komutun adını yaz, bulunan seçeneklerden istediklerini al.
  Man sayfası yoksa `--help` çıktısını yapıştır. Var olan tanımı da aynı yolla güncelle;
  elle düzenlediklerin yerinde kalır.
- **Kendi tanımın:** seçenek, grup, kural, uyarı ve kalıpları görsel düzenleyicide ya da JSON
  olarak değiştir. Yerleşik bir tanımı bozarsan tek tıkla ilk hâline döner.

### Oturumlar: her projeye bir tane

![Oturum listesi ve sağ tık menüsü](docs/screenshots/sessions-tr.png)

- Oturum, bir işin terminallerini bir arada tutar. **+** ile istediğin kadar aç.
- 10 saniyeden uzun süredir komut çalışan oturumlar en üstte, sonra öteki açıklar, en altta kapalılar
  durur. Her öbeğin içindeki sırayı sürükleyerek sen belirlersin.
- Listenin üstündeki süzgeç simgesi oturumları adına, terminal adına ya da klasörüne göre süzer;
  *Açık* yalnız açık oturumları bırakır. Enter ilk oturumu açar, Esc süzgeci kapatır.
- *Oturumu kapat* (karttaki güç simgesi) terminalleri sonlandırır ama oturum listede kalır. Yeniden açınca
  sekmeler, düzen ve klasörler yerindedir; kabuklar baştan başlar.
- Komut çalışan oturum yeşile döner; işin nerede sürdüğünü görürsün.
- Her oturumun, ortak geçmişin yanında kendi komut geçmişi de vardır.

### Ajanlar: yan yana çalıştır

- Her ajana bir terminal, her projeye bir oturum aç. Bir oturumda en çok 3×3 terminal yan yana durur;
  ötekiler sekmelerinde çalışmayı sürdürür.
- Sekme, çalışan ajanın verdiği başlığı gösterir. 10 saniyeden uzun süredir çalışan oturumlar listenin
  başına geçer.
- Ajan yanıtını bitirince ya da onay bekleyince zil çalarsa sekmesinde ve oturumunda sarı nokta
  çıkar. Bildirim de gelir: pencere öndeyse sağ altta, arkadaysa masaüstünde; tıklayınca o terminale
  gidersin. Aynı terminalin yinelenen zilleri, sen o terminale bakana, CmdNemo'ya dönene ya da
  CmdNemo'dan ayrılana kadar yeniden bildirilmez.
- **Codex** varsayılan ayarıyla zil çalar. **Claude Code** için `~/.claude/settings.json` dosyasına
  şunu ekle:

  ```json
  { "preferredNotifChannel": "terminal_bell" }
  ```

- Zil çalan her program aynı işareti verir. Kabuğun kendi zili, ör. sonuçsuz Tab, sayılmaz.
- CmdNemo ajanlara görev dağıtmaz ve dosyalarını birbirinden ayırmaz. Aynı depoda birkaç ajan
  çalıştıracaksan her birine ayrı bir `git worktree` aç.

### Notlar: metin ve yapılacaklar

![Notlar sekmesi: geciken maddesi olan bir yapılacaklar listesi ve uzunları kısaltılmış metin notları](docs/screenshots/notes-tr.png)

- *Notlar* sekmesi sağ panelde, *Komutlar* ile *Yapay zekâ* arasındadır. Üzerindeki sayı, arşivdekiler
  dışında kaç notun olduğunu gösterir.
- **Metin notu** serbest metindir. **Yapılacaklar listesi** işaretlenen maddelerden oluşur; her
  maddenin isteğe bağlı, kendi hedef tarihi vardır.
- Tarihi geçen, bitmemiş maddeler kırmızı görünür ve listeleri üste çıkar. Hedefi bugün olan
  madde henüz gecikmiş sayılmaz.
- Başlık çubuğundaki zil geciken maddeleri sayar; tıklayınca yalnız onlar listelenir.
- İstersen notu bir oturuma bağla, *Bu oturum* ile yalnız onun notlarını gör. Oturumu silersen
  not kalır.
- Arama başlıklara, metne ve maddelere bakar. Silinen not *Geri al* ile döner.
- Uzun notların kartta yalnız baş tarafı görünür; nota tıklayınca büyük bir pencere açılır.
  Orada notun tamamını okur, başlığını ve içeriğini düzenleyip *Kaydet*'e basarsın. Esc ya da çarpı
  kaydetmeden kapatır; madde işaretleri hemen kaydedilir.
- Yeni not en üste gelir; karttaki oklar notu yukarı ya da aşağı taşır. Geciken maddesi olan
  listeler hep üstte kalır.
- Karttaki kutu simgesi notu *Arşiv* sekmesine kaldırır. Arşivin kendi araması vardır, notlar
  onar onar sayfalanır ve gecikmiş sayılmaz. Aynı simge notu geri getirir.

![Büyük pencerede açılmış, başlığı ve metni düzenlenebilen bir not](docs/screenshots/note-open-tr.png)

### Şifrelerim: kilitli kasa

- *Komutlar → Şifrelerim* sunucu ve hesap şifrelerini tutar. Tıklayınca etkin terminale
  yapıştırılır; Enter'a sen basarsın, pano kullanılmaz.
- Çalıştır düğmesi şifreyi yapıştırıp Enter'a da basar. Kabuk komut beklerken şifreyi göndermez;
  böylece şifre komut olarak çalışmaz ve geçmişe girmez.
- Kasa parolasını ilk kullanımda sen belirlersin; hiçbir yerde saklanmaz. Unutursan kasayı
  sıfırlarsın: içindeki şifreler silinir, geri kalan her şey durur.
- 10 dakika kullanılmayınca (bilgisayarın uykuda geçirdiği süre dahil) ve program kapanınca
  kilitlenir; **Kilitle** düğmesi hemen kilitler.
- Kayıtlar, adları dahil, XChaCha20-Poly1305 ile şifrelenir; anahtar parolandan Argon2id ile
  türetilir.
- Parola sorusuna değil de komut satırına yapıştırılan şifre ekranda görünür ve o komutla
  geçmişe girer.

### Yapay zekâ: komutu tarif et

![Yapay zekâ sekmesi: düz cümleyle sorulan soru, önerilen komut ve terminaldeki çıktısı](docs/screenshots/ai-tr.png)

- *Yapay zekâ* sekmesini aç ve hizmet seç. Claude, OpenAI, Ollama ve OpenRouter'ın adresi hazır
  gelir; *Diğer* ile OpenAI uyumlu ya da Claude Messages biçimindeki her adres kullanılabilir.
- Yanıttaki komutlar yapıştırılacak, çalıştırılacak ya da kaydedilecek kartlara dönüşür. Hiçbiri
  kendiliğinden çalışmaz. Yıkıcı görünenler işaretlenir ve yalnız yapıştırılır; bu denetim
  kabadır, çalıştırmadan önce oku.
- Sorun, sistemin ve kabuğunun adı ve bulunduğun klasör gönderilir; aynı sohbetteki
  önceki sorular ve yanıtlar da gider. Terminal çıktısı gönderilmez.
- Sorular, yanıtlar ve komutlar tarihleriyle saklanır. Sekme, sohbetlerini son komutlarıyla listeler;
  ara, tıklayıp sürdür ya da *Yeni* ile boş bir sohbet başlat.
- Kalem simgesi sohbeti adlandırır; soruda ise soruyu, yanıtı ve komutlarını düzenler. Silinen sohbet
  ya da soru *Geri al* ile döner. Yanıtsız kalan soru yeniden sorulabilir.
- API anahtarı kasada saklanır. Sohbetler veritabanında şifresiz durur; soruya parola yazma.

### Düzen: satır × sütun

![Terminal düzenini kareler üzerinde seçme](docs/screenshots/layout-tr.png)

- Terminallerin sağ üstündeki ızgara düğmesine tıkla, kareler üzerinde gezinerek seç:
  yan yana 1×3, 2×2, en çok 3×3. Bulunduğun sekmenin terminali ilk göze geçer, öteki
  gözler boş başlar, sekmelerin sırası değişmez.
- Sekmeler çubuğa sığmayınca *+* düğmesi sağda sabit kalır, yanında aşağı ok çıkar. Ok, oturumun
  bütün terminallerini numarası, adı ve durumuyla listeler; seçtiğine geçersin.
- Sekme sırasını değiştirmek için sekmeyi başka bir sekmenin üzerine sürükle.
- Yer değiştirmek için sekmeyi ya da göz başlığını başka göze sürükle.
- Bölünmüş terminaller, bölünme simgeli tek bir sekmede toplanır. Başka sekmeye geçince o
  terminal tek başına görünür; bölünmüş sekmeye dönünce düzen bıraktığın gibidir.
- Göz başlığındaki ayırma simgesi o terminali sekmelere döndürür; bölünmüş sekmedeki simge
  hepsini döndürür.
- Sekmeyi ya da göz başlığını soldaki bir oturuma sürükleyerek terminali, içinde çalışan
  programla birlikte oraya taşı.
- Boş göz, yeni terminal açmayı ya da sekmelerden birini oraya almayı önerir. Küçülen
  düzene sığmayan terminaller sekmelerinde çalışmaya devam eder.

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

### Temalar: gözüne göre

- Ayarlar'dan seç, hemen uygulanır: Tokyo Night, Storm ve Moon; Catppuccin Latte, Frappe,
  Macchiato ve Mocha; Gruvbox Light ve Dark; Ayu Light ve Dark.
- Terminale arayüzden ayrı bir tema ver; terminal renklerinin önizlemesi listede görünür.
- Arayüz ve konsol yazı tipi ayrı ayrı seçilir. İkincil metinlerin ve kenarlıkların
  karşıtlığı her temada okunur düzeye çekilir.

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

Denetim her açılıştan hemen sonra, açık kaldıkça da günde bir yapılır; GitHub'a program sürümünden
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

## Hızlı başlangıç

Boş listeyle başlamak zorunda değilsin: hazır yedekteki komutları kullanabilirsin. İçinde 76
kartta 235 açıklamalı komut var.

1. [commands-tr.cnemo](backups/commands-tr.cnemo) dosyasını indir
   ([İngilizcesi](backups/commands-en.cnemo)); ikisi de paketin `backups` klasöründe bulunur.
2. Başlık çubuğundaki dişliyle Ayarlar'ı aç, *Komutlar ve veriler* satırında *Geri yükle…* düğmesine basıp dosyayı seç.
3. *Komutları ekle* de. Yalnız sende olmayanlar eklenir.

Yeni kurulum bu komutlarla, sistemin dilinde zaten gelir. Yedek, onları sildiysen ya da
değiştirdiysen geri almak, ya da öbür dilde kullanmak içindir.

## Kullanım

**Komutlar.** Her kayıtlı komut, birden çok kalıp tutabilen bir karttır. Kartı oluşturucuda açıp
hazır bir kalıp seçebilir, komutu seçeneklerinden kurabilir ya da o karttan çalıştırdığın veya
kopyaladığın son 10 komuttan birini yineleyebilirsin. Oynat simgesi kartın son komutunu yeniden
çalıştırır; yanındaki okla başka birini seçersin. `{{ad}}` alanı olan komutlar çalıştırılmaz,
önce doldurman için terminale yapıştırılır. Geçmişteki yer imi simgesi komutu kayıtlılara ekler.
Boşlukla başlayan komutlar geçmişe yazılmaz. Kopyala düğmesi komutu çalıştırmadan doğrudan
terminale yapıştırır; panondaki içerik değişmez.

Yeni komut düz metin, parametrik (`tar` gibi kuralları olan seçenekler) ya da `|`, `&&`, `||`
ve `;` ile bağlanan bir zincir olabilir. Parametrik tanımlar Ayarlar'ın solundaki `>_`
simgesinden görsel olarak düzenlenir; istersen JSON kaynağını da görüp değiştirebilirsin.
Değer alan bir seçeneğin altına kesin değerini yaz; boş bırakırsan `{{ad}}` alanı kalır ve
terminalde doldurulur.
*Man sayfasından ekle*, seçenekleri komutun man sayfasından ya da yapıştırdığın `--help`
çıktısından çıkarır; var olan tanımı da aynı yolla güncelleyebilirsin. `tar`, `grep`, `find`
ve `rsync` gibi 27 parametrik tanım uygulamayla gelir.

### Kısayollar

| Kısayol | İşlem |
| --- | --- |
| ↑ ↓, Enter, Ctrl+Enter, Esc | Komut aramasında: gez, yapıştır, çalıştır, konsola dön |
| Enter, Shift+Enter, Esc | Çıktı aramasında: yukarıdaki, aşağıdaki eşleşme, kapat |
| Ctrl+Shift+Space | Doldurulacak sonraki alan |
| Ctrl+Shift+O | Yeni oturum |
| Ctrl+Shift+PageUp / PageDown | Açık oturumlar arasında geç |
| Ctrl+Shift+T / W | Terminal aç / kapat |
| Ctrl+Tab, Ctrl+Shift+Tab, Alt+1…9 | Terminal değiştir |
| Ctrl+Shift+B / E | Sol / sağ paneli aç-kapat |
| Ctrl+Shift+C / V | Kopyala / yapıştır |
| Ctrl+tık | Bağlantıyı aç; dosya ya da klasörde menü aç |
| Shift+PageUp / PageDown | Çıktıyı sayfa sayfa kaydır |
| Ctrl + / − / 0 | Yazı boyutu |

Çıktıdaki dosya yolları terminalin şu anki klasörüne göre aranır; boşluklu, tırnaklı ve alt
satıra sarılmış yollar da tanınır. Ctrl basılıyken tıklanabilir metnin altı çizilir. Terminal SSH ile uzak bir makineye bağlıyken dosya açılmaz,
bir bildirim çıkar; web adresleri çalışmaya devam eder. Yerel `tmux` içindeki SSH fark edilmez.

Ayarlar, yardım, arama ve yeni komut kısayolla değil, düğmeleriyle açılır. Oturumda tek terminal
varsa Alt+1…9 içindeki programa gider.

Bu kısayollar ve bütün özellikler, başlık çubuğundaki kitap simgesiyle açılan *Yardım*
penceresinde de anlatılır.

vim gibi fareyi kullanan programlarda sağ tık menüsü Shift+sağ tık ile açılır.

## Verilerin

Her şey `~/.local/share/CmdNemo/commands.db` dosyasındadır; başka dosya için `CMDNEMO_DB`
değişkenini kullan. Geçmişte hassas metin olabileceğinden klasörü yalnız sen okuyabilirsin.

### Yedekleme ve geri yükleme

Ayarlar'daki *Komutlar ve veriler* satırından:

- **Yedekle → Her şey:** komutlar, oturumlar, notlar, yapay zekâ sohbetleri, geçmiş, ayarlar ve
  şifreli hâliyle kasa.
  Hassas metin içerebilir, paylaşma. İstersen yedeğe parola koyabilirsin; o parola unutulursa
  yedek açılamaz.
- **Yedekle → Yalnız komutlar:** kartlar, kalıplar, kendi tanımların ve kategorilerin. Oturumlar,
  notlar, sohbetler, geçmiş ve son komutlar yazılmaz, bu yüzden paylaşabilirsin. Önce kendi eklediğin komutlarda
  sunucu adı ya da parola olmadığına bak.
- **Geri yükle…** iki yol sunar. *Komutları ekle* yalnız sende olmayanları ekler, başka bir şeye
  dokunmaz. *Yedektekiyle değiştir* verilerinin yerine yedektekileri koyar: yalnız komutları
  içeren yedekte oturumların, notların, sohbetlerin ve geçmişin kalır, tam yedekte her şey değişir ve program yeniden
  başlar.

Değiştirmeden önce şu anki verilerin, veritabanının yanına
`cmdnemo-before-restore-<tarih>.cnemo` adıyla kaydedilir; vazgeçersen onu geri yükle. Yedekler
`.cnemo` uzantılı ikili dosyalardır (zstd ile sıkıştırılmış CBOR). 0.8.0 ve öncesinin JSON
yedekleri artık açılmaz.

### Yer açma

Ayarlar'daki *Depolama* bölümü kaplanan yeri gösterir. Geçmişin tümünü ya da 30 veya 90 günden
eskisini silebilir, saklanacak en fazla komut sayısını seçebilir, programın sürüm geçişlerinde ve
geri yüklemelerde aldığı eski kopyaları kaldırabilirsin. Veritabanı dosyası silmeyle küçülmez,
boşalan yer yeni kayıtlarda kullanılır; silinen metin üzerine yazılana dek dosyada kalabilir.

Eski sürümden geçerken veritabanı önce `commands.db.v<sürüm>.bak` olarak kopyalanır, sonra hazır
komutlar bir kez eklenir; sildiklerin geri gelmez.

## Geliştirme

```sh
cargo test
UPDATE_BACKUPS=1 cargo test starter_backups   # hazır komutlar değişince backups/ klasörünü yenile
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
