![AI Usage Tracker](src-tauri/icons/128x128.png)

# AI Usage Tracker

**Claude Code, Codex, Antigravity ve OpenCode kullanımınızı, API eşdeğeri maliyetinizi ve plan limitlerinizi tek yerden izleyin.**

Windows, macOS ve Linux için, verilerinizi bilgisayarınızda tutan bir uygulama. Yapay zekâ araçlarınızın bilgisayarınıza zaten yazdığı kullanım kayıtlarını okur, kendi arşivini tutar ve token sayınızı, API eşdeğeri maliyetinizi ve canlı limit yüzdelerinizi gösterir. Hesap, bulut ya da telemetri yok.

[![Windows, macOS ve Linux için indir](https://img.shields.io/badge/%C4%B0ndir-Windows%20%C2%B7%20macOS%20%C2%B7%20Linux-2563eb?style=for-the-badge)](../../releases/latest)

![Windows 10 | 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?style=flat-square&logo=windows&logoColor=white) ![macOS 11+](https://img.shields.io/badge/macOS-11%2B-000000?style=flat-square&logo=apple&logoColor=white) ![Linux x86_64](https://img.shields.io/badge/Linux-x86__64-FCC624?style=flat-square&logo=linux&logoColor=black) [![Lisans: Apache 2.0](https://img.shields.io/badge/lisans-Apache%202.0-64748b?style=flat-square)](LICENSE)

[Özellikler](#özellikler), [Kurulum](#kurulum), [Gizlilik](#gizlilik), [Nasıl çalışır](#nasıl-çalışır), [Kaynaktan derleme](#kaynaktan-derleme), [English](README.md)

![Genel bakış ekranı: Claude, Codex ve Antigravity'nin şu anki limitleri, önbelleği ilk dolacak konuşmalar, dönemin toplamları ve Claude Code, Codex, Antigravity ve OpenCode için 30 günlük trend. Yanında bugünkü token sayısını, limit halkalarını ve OpenCode kullanımını gösteren masaüstü widget'ı](assets/readme/hero-tr.webp)

- **Verileriniz sizde kalır.** Prompt ve yanıtlarınız uygulamanın arşivine hiçbir zaman girmez. Uygulama yalnızca sayıları ve meta verileri bilgisayarınızdaki bir SQLite dosyasında tutar ve hiçbir yere göndermez.
- **Her sayının nereden geldiğini bilirsiniz.** Araçların kendi kayıtlarından gelen değerler doğrudan görünür, hesaplanan değerler **≈ Tahmini** etiketiyle işaretlenir ve **?** ipuçlarında açıklanır. Hiçbir değer sessizce tahmin edilmez.
- **Limitinize takılmadan çalışın.** Claude, Codex ve Antigravity'nin 5 saatlik ve haftalık limitleri birkaç dakikada bir okunur. Her pencerenin ne zaman dolacağını önceden görür, dolmadan bildirim alırsınız.

![Kısa bir tur: Genel bakışta trend ve abonelik değeri, hesap filtresi, dolma tahminleriyle Limitler, Limit geçmişi, Plan ve hesaplar sekmesinde abonelik değeri grafikleri, Verimlilik önerileri, Kullanım gün gün ve model karşılaştırması, bir konuşmanın zaman çizelgesi, Paylaş özet kartları, pencere zamanlayıcı, görev çubuğu simgesi ve widget yerleşimleri](assets/readme/demo-tr.webp)

## Özellikler

### Limitlerinizi anlık izleyin

5 saatlik ve haftalık limitleriniz Claude Code'un, Codex'in ve Antigravity CLI'ın resmi arayüzlerinden okunur, bu yüzden gördüğünüz sayılar araçların gösterdiğiyle aynıdır. Her pencere için, pencerenin başından bu yana ortalama hızınıza dayanan bir dolma tahmini görürsünüz. Kısa bir yoğunluk, bütün pencere öyle geçecekmiş gibi hesaplanmaz.

![Limitler sayfası: sıfırlanmadan dolacak limit, sıradaki sıfırlanma, başka bir hesapla devam etme önerisi ve kullanımdaki Claude ve Codex hesaplarının dolma tahminli 5 saatlik ve haftalık pencereleri](assets/readme/limits-tr.webp)

- Son okumadan sonra aracı kullandıysanız güncel değer bilinemez. Uygulama o zaman son okumayı zamanıyla birlikte gösterir ("3 saat önce %46" gibi), panel ve menü çubuğu da bu okumayı "~" ile işaretler.
- Yüzdeleri **kullanılan** ya da **kalan** olarak görebilirsiniz (**Ayarlar → Görünüm**). Genel bakış, limitler sayfası, masaüstü widget'ı ve menü çubuğu panelindeki aktif limit çubuklarında pencere süresinin ne kadarının geçtiğini gösteren bir işaret bulunur; böylece hızınızın pencere süresinin önünde mi gerisinde mi olduğunu tek bakışta görürsünüz. Uyarı renkleri **Ayarlar → Bildirimler ve eşikler** bölümündeki **Dikkat** ve **Kritik** seviyelerine göre değişir (varsayılan %70 ve %90).
- Okuma yoksa **Plan ve hesaplar** sekmesinde her pencere için kendi limit tahmininizi belirleyebilirsiniz. Yüzde o zaman **≈ Tahmini** olarak gösterilir.
- Her projenin limitten aldığı pay tahmin edilir. Web ya da telefon gibi başka yerlerdeki kullanımınız **Yerel kayıtlarda olmayan kullanım** satırında ayrı görünür.
- Claude planınızda Fable için ayrı bir haftalık limit varsa ayrı bir pencere olarak görünür. Yalnızca Fable ile yapılan istekler sayılır ve limit dolarsa Claude Code başka bir modele geçmenizi ister. Bu limiti **Göstergeler** sayfasından widget'a, menü çubuğu metnine ve kontrol paneline ekleyebilirsiniz.

**Birden fazla hesap.** Her Claude ve Codex hesabının limiti, geçmişi ve dolma tahmini ayrı görünür. **Limitler** sayfasının **Plan ve hesaplar** sekmesinde her hesaba ad verip planını seçebilirsiniz. Bir istek, yalnızca kayıtlar bunu kesin gösteriyorsa bir hesaba yazılır. Gerisi **Tanımlanmamış hesap** altında kalır. Aynı Claude ayar klasöründe hesap değiştiriyorsanız [Canlı yakalama](#canlı-yakalama) altındaki yerel telemetri alıcısını açın. Kullandığınız hesap dolunca **Limitler** sayfası hangi hesapla devam edebileceğinizi söyler (**Otomasyonlar** sayfasından yönetilir).

![Plan ve hesaplar sekmesinde Claude ve Codex hesapları: her birinin adı, kullanımdaki hesap, planı, aylık ücreti ve yenilenme günü, görüldüğü tarihler, istek sayısı ve hesabı belirlenemeyen istekler](assets/readme/accounts-tr.webp)

**Bildirimler.** Bir limit uyarı eşiğini geçince, dolunca ve sıfırlanınca bildirim alırsınız. Haftalık limitin sıfırlandığı, o hafta kullandıysanız bildirilir. 5 saatlik ve Fable limitlerinde bu bildirim yalnızca limit dolduysa gelir. Haftalık limitinizin en az %30'u kullanılmadan sıfırlanmak üzereyse ya da bir araçta giriş yapılmadığı için limitleri okunamıyorsa da haber alırsınız. Bildirimleri **Ayarlar → Bildirimler ve eşikler** bölümünden seçin. Windows'ta bildirimler uygulamanın Başlat menüsü kısayolu üzerinden gelir, bu yüzden kısayolu silmeyin.

**Otomasyonlar ve ortak izin paneli.** Bir aracın ayar dosyasını değiştiren ya da modele istek gönderen tüm özellikler **Otomasyonlar** sayfasında (veya **Kaynaklar → Canlı yakalama** altında) yer alır ve açılmadan önce aynı beş soruluk onay panelini gösterir: ne zaman çalışır, hangi konuşmaları etkiler, hangi dosyayı değiştirir, model isteği gönderir mi ve nasıl kapatılır.

- **Limit sıfırlanınca devam et.** Kullanım limiti bir Claude Code konuşmasını işin ortasında keserse, uygulama limit sıfırlanınca konuşmayı devam ettirebilir. **Otomasyonlar** sayfasından açın. Limit sıfırlanınca konuşmaya, kaldığı yerden devam etmesini söyleyen tek bir mesaj gider. Konuşma açık, bilgisayar uyanık kalmalı. Yapılan iş de diğer kullanımlar gibi plan limitinizden düşer.
- **Limit dolmadan devir notu.** Bir Claude Code ya da Codex konuşması 5 saatlik ya da haftalık limitinin %95'ine gelince uygulama, ondan bir kez ne yaptığını ve sırada ne olduğunu yazmasını ister. **Otomasyonlar** sayfasından açın ve her aracı kartta ayrıca yönetin. Limit konuşmayı durdurunca gelen bildirimdeki **Codex'te devam et** (ya da **Claude'da devam et**) düğmesi, diğer aracı projenin klasöründe bu notla başlatır. Antigravity CLI (`agy`) kuruluysa bildirim **Antigravity'de devam et** düğmesini de sunar. Antigravity her projede ilk açılışta klasöre güvenip güvenmediğinizi bir kez sorar. Başka bir araçta devam ederseniz durmuş konuşma, limit sıfırlanınca kendiliğinden devam etmez. Böylece iki ajan aynı dosyalar üzerinde çalışmaz. Notlar 14 gün sonra silinir.
- **Pencere zamanlayıcı.** Claude'un 5 saatlik penceresi ilk isteğinizle başlar. **Otomasyonlar** sayfasındaki **Pencere zamanlayıcı** anahtarını açın ve bir saat seçin. Uygulama pencereyi o saatte sizin yerinize açar. 06:00'yı seçerseniz pencere 11:00'de sıfırlanır ve öğleden sonrayı ikinci bir pencereyle geçirirsiniz. Kart, çalışma saatlerinize göre bir saat de önerebilir. Her çalışma kendi Claude Code'unuzla çok küçük bir istek gönderir (Haiku, 1.000 ile 1.500 token arası) ve bu istek plan limitinizden düşer. O saatte uygulama açık, bilgisayar uyanık olmalı. Claude Code planınız yerine bir API anahtarı, Amazon Bedrock, Google Vertex AI ya da Microsoft Foundry kullanıyorsa istek gönderilmez. **Limitler** sayfasının **Plan ve hesaplar** sekmesinde Claude için API planı ya da Ultra gibi 5 saatlik limiti olmayan bir plan seçiliyse zamanlanmış çalışma da istek göndermez.

| ![Otomasyonlar sayfası](assets/readme/automations-tr.webp) | ![Açılmış pencere zamanlayıcı](assets/readme/scheduler-tr.webp) |
|---|---|
| **Otomasyonlar**: iki konuşmanın beklediği limit sonrası devam, Claude Code ve Codex için devir notları ve pencere zamanlayıcı | **Pencere zamanlayıcı**: 06:00'dan başlayan günün pencereleri, çalıştığı günler, çalışma saatlerinize göre önerilen saat ve son çalışmalar |

### Geçmiş limit pencerelerinizi inceleyin

**Limitler** sayfasındaki **Geçmiş** sekmesi, okumalarınızın kapsadığı her 5 saatlik ve haftalık pencereyi listeler. Her pencerenin ne kadar dolduğunu, dolup dolmadığını, ne kadar sürede dolduğunu ve o sırada bu bilgisayarda ne kadar kullandığınızı görürsünüz. Uygulama, sonuna kadar izlediği pencerelerden bir pencerenin tamamının API eşdeğeri olarak kaça denk geldiğini tahmin eder.

![Limit geçmişi: sağlayıcı, hesap, pencere, dönem ve durum filtreleri, pencere istatistikleri, kullanımdaki her hesap için bir pencerenin API değeri ve her pencerenin en yüksek kullanımını hesap bazında gösteren grafik](assets/readme/history-tr.webp)

### Verimlilik, öneriler ve plan tavsiyesi

**Verimlilik → Öneriler** sekmesi kendi kayıtlarınızdan bulgular çıkarır: uzun bir aradan sonra baştan yazılan önbellek, alt ajan önbellek kaçırmaları, uzun bağlam ek ücretleri, büyük modelle yapılan kısa işler ve sık hata veren araçlar gibi. Her bulgu dayandığı sayıları ve ne yapabileceğinizi gösterir. Tutarlar API eşdeğeridir. Abonelikle kullanıyorsanız bunları ödemezsiniz, ama kullanımınızın büyüklüğünü gösterirler.

![Verimlilik Öneriler sekmesi: önlenebilir ek maliyet, önbelleğin yeniden yazılması, uzun bağlam ek ücreti ve sık hata veren araç çağrıları bulguları, her Claude ve Codex hesabı için plan önerisi ve bir hesap limitlere takılırken diğerinin rahat olduğunu söyleyen not](assets/readme/tips-tr.webp)

**Plan önerisi.** Uygulama son 28 güne bakar ve limitleriniz sık doluyorsa bir üst plan önerir. Daha küçük bir planı yalnızca sağlayıcı planlar arasındaki oranı yayımladıysa (Claude) ve kullanımınız alt plana sığacaksa önerir. Claude okumaları Max 5x ile Ultra'yı ayırmadığı için planınızı **Limitler → Plan ve hesaplar** sekmesinden seçin.

**Önce ve sonra.** **Verimlilik → Önce ve sonra** sekmesinde MCP sunucusu eklemek ya da `CLAUDE.md` dosyasını kısaltmak gibi bir değişiklik yaptığınız günü işaretleyin. Uygulama o günden önceki ve sonraki günleri karşılaştırır: konuşma başına maliyet, başlangıç yükü, araç hata oranı ve önbellek isabeti. Bu karşılaştırma o gün çevresinde neyin değiştiğini gösterir, değişikliğinizin buna yol açtığını göstermez.

**Abonelik değeri.** **Genel bakış**, her sağlayıcıdaki API eşdeğeri kullanımınızın plan ücretinize oranını ortak bir ölçekte gösterir ("4,7×"). Yenilenme gününüzü girdiyseniz bu abonelik dönemini, girmediyseniz son 30 günü sayar. Tam grafik ve planın kendini hangi gün amorti ettiği **Limitler** sayfasının **Plan ve hesaplar** sekmesinde yer alır. Liste fiyatları [`config/plans.json`](config/plans.json) dosyasındadır ve resmi [Claude](https://claude.com/pricing) ve [ChatGPT](https://learn.chatgpt.com/docs/pricing) sayfalarından doğrulanmıştır. Kendi fiyatınızı ya da yenilenme gününüzü **Plan ve hesaplar** sekmesinden girin. Sohbet kullanımı yerel kayıtlarda olmadığı için gerçek değer daha yüksek olabilir.

![Plan ve hesaplar sekmesinde abonelik değeri: Claude, Codex ve Antigravity'nin son 30 günde plan ücretiyle karşılaştırması, gün gün birikan API değeri ve plan ücretini geçtiği gün](assets/readme/value-tr.webp)

**Aylık bütçe.** **Limitler** sayfasının **Plan ve hesaplar** sekmesinden API eşdeğeri için aylık bir sınır belirleyin. **Genel bakış** bu ayki harcamanızı, kalan günleri ve bu hızla ay sonunda nereye varacağınızı gösterir. Bütçenin %80'ine ulaştığınızda ve bütçeyi aştığınızda bildirim alırsınız.

![Genel bakıştaki bütçe kartı: bu ayki harcama ve 600 dolarlık bütçe, kalan günler ve bu hızla ay sonunda varılacak tutar](assets/readme/budget-tr.webp)

### Kullanımınızı gün gün görün

**Kullanım → Zaman** sekmesi dönemi gün gün, sütun ya da takvim olarak gösterir. En yoğun gününüzü, aktif gün serilerinizi ve hafta sonu payınızı da burada görürsünüz. Bir gün seçtiğinizde o günün saat saat kullanımı, araçları, modelleri, projeleri ve en yüksek limit okumaları açılır. Zaman serisi, sütun, limit geçmişi ve konuşma zaman çizelgesi grafikleri yakınlaştırma, kaydırma, sürükleyerek aralık seçme ve **0'dan** / **En düşük–En yüksek** Y ekseni ölçekleme seçeneklerini destekler.

![Kullanım Zaman sekmesi: araç, model, proje ve hesap filtreleri, Claude Code, Codex, Antigravity ve OpenCode için günlük sütunlar, en yoğun gün ve aktif gün serileri ve gün görünümü](assets/readme/daily-tr.webp)

### Aynı işin başka bir modelle ne tutacağını görün

**Kullanım → Modeller ve araçlar** sekmesi dönemdeki isteklerinizi aynı token sayılarıyla fiyat listesindeki her modele göre yeniden hesaplar ve en ucuzdan başlayarak listeler. Model aileleri aynı metni farklı sayıda token'a böldüğü için aileler arasındaki karşılaştırma yaklaşıktır.

![Gerçek maliyeti, aynı isteklerin diğer Claude, GPT ve Gemini modelleriyle tutacağı maliyetle karşılaştıran grafik](assets/readme/compare-tr.webp)

### Alt ajanların ve araçların payını görün

**Kullanım → Modeller ve araçlar** sekmesi alt ajanların ana konuşmanın yanında ne kadar tuttuğunu, her aracın kaç kez çağrıldığını ve çağrıların ne sıklıkla hata verdiğini de gösterir. Yalnızca aracın adı ve sonucu saklanır, girdisi ve çıktısı hiçbir zaman saklanmaz.

Aynı sekmedeki listede bir modeli açarak kullanımını çaba düzeyine (effort) göre görün. Açılan tabloda `max`, `xhigh`, `high` gibi her düzeyin istek sayısı, token sayısı, tutarı ve payı yer alır. **Konuşmalar** sayfasında açtığınız bir konuşmada da kullanılan düzeyleri görürsünüz. Düzeyi Claude Code ve Codex kendi kayıtlarına yazar. Kaydı silinmiş olanlar gibi düzeyi bilinmeyen istekler diğerlerinin yanında **Kaydedilmemiş** olarak görünür. Antigravity ve OpenCode isteklerinde düzey yoktur, bu yüzden yalnızca onlarda kullanılan bir modelde düzey görünmez.

![Alt ajanlar tablosu: istek, token ve maliyetin ana konuşma ile Explore gibi alt ajanlar arasındaki dağılımı](assets/readme/agents-tr.webp)

### Konuşmalarınızı, önbelleği, bağlamı ve projelerinizi inceleyin

| ![Konuşmalar sayfası](assets/readme/sessions-tr.webp) | ![Verimlilik Önbellek sekmesi](assets/readme/cache-tr.webp) |
|---|---|
| **Konuşmalar**: her konuşmanızın süresi, modelleri, maliyeti ve en büyük bağlamı | **Verimlilik → Önbellek**: her konuşmanın önbelleğinin kalan süresi, isabet oranı, yeniden kullanım ve önbelleğin size gerçekte ne kazandırdığı |

**Konuşmalar.** **Konuşmalar → Liste** sekmesinde bir konuşmayı açınca isteklerinin zaman çizelgesini görürsünüz. Önbelleğin yeniden yazıldığı yerler, alt ajanlar ve araç çağrıları da işaretlidir.

![Konuşmalar sayfasında açılmış bir konuşma: tokenlar, ortalama bağlam, önbellek isabeti, model, araç ve konuşma kimliği, altında önbellek yeniden yazımı, alt ajan istekleri ve araç çağrılarıyla zaman çizelgesi](assets/readme/session-tr.webp)

**Tur maliyeti.** Tur, tek bir istem ve onun tetiklediği her şeydir: istekler, alt ajanlar ve onların araç çağrıları. **Konuşmalar → Turlar** sekmesi dönemdeki turları en pahalıdan başlayarak listeler. Böylece tek bir isteminizin neye mal olduğunu görürsünüz ("14:32'deki tur: 84 istek, 3 alt ajan, 11,40 $"). Turlar Claude Code ve Codex kayıtlarından gelir, istem metni hiçbir zaman okunmaz.

**Önbelleğin kalan süresi.** Claude, bir konuşmanın önbelleğini 5 dakika ya da 1 saat kullanılmazsa siler. **Verimlilik → Önbellek** sekmesi her Claude Code konuşmasının önbelleği için konuşmanın Claude Code'daki ya da Claude uygulamasındaki adıyla geri sayım gösterir; Genel bakış şeridi, widget ve menü çubuğu da önbelleği ilk dolacak konuşmayı gösterir. Durum satırı köprüsü açıksa Claude Code'un kendi durum satırı, o konuşmanın önbelleğinin ne zaman silineceğini gösterebilir. Süre dolmadan devam ederseniz sonraki istek önbelleği yeniden yazmak yerine ucuza okur. Sayacın nerede görüneceğini **Ayarlar → Görünüm**, süre dolmadan gelen uyarıyı ise **Ayarlar → Bildirimler ve eşikler** bölümünden seçin.

**Önbellek tazeleme.** Bir konuşmanın yanındaki **Tazele**, Claude Code'a kısa bir turda önbelleği okutur ve önbelleğin süresi baştan başlar. **Otomasyonlar** sayfasındaki **Önbellek tazeleme** bunu önbellek dolmadan kısa süre önce kendisi yapar. Tazelemelerin toplamı önbelleği yeniden yazmaktan pahalıya gelecekse durur. Her tazeleme plan limitinizden bir önbellek okuması kadar düşer ve bildirim sesi gibi kendi Stop hook'larınız da her tazelemede çalışır. Uygulama ilk seferde Claude Code ayarlarınıza bir hook eklemeden önce size sorar (bkz. [Uygulamanın bilgisayarınızda değiştirdikleri](#uygulamanın-bilgisayarınızda-değiştirdikleri)).

**Önbellek neden yeniden yazıldı.** Durum satırı köprüsü açıksa **Verimlilik → Önbellek** sekmesi, Claude Code'un önbelleği neden yeniden yazmak zorunda kaldığını toplar (örneğin değişen bir MCP sunucusu, sistem istemi ya da model) ve bu yeniden yazmaları projelere göre gruplar.

| ![Verimlilik Bağlam sekmesi](assets/readme/context-tr.webp) | ![Kullanım Projeler sekmesi](assets/readme/projects-tr.webp) |
|---|---|
| **Verimlilik → Bağlam**: istemlerinizin ne kadar büyüdüğü ve uzun bağlam ek ücreti | **Kullanım → Projeler**: proje ve git dalı bazında kullanım |

**Başlangıç yükü.** Her konuşma sizin yazmadığınız bir metinle başlar: sistem istemi, araç tanımları, `CLAUDE.md` gibi bellek dosyaları ve MCP sunucularınızın ekledikleri. **Verimlilik → Bağlam** sekmesi bu yükü her proje için, arttığı ya da azaldığı günle birlikte gösterir.

### Her şeyi tek kısayolla bulun

Mac'te **Cmd+K**, Windows ve Linux'ta **Ctrl+K** ile istediğiniz sayfaya, sekmeye, ayara, projeye, modele ya da konuşmaya geçin. Buradan temayı da değiştirebilir, widget'ı gösterip gizleyebilir ve güncellemeleri denetleyebilirsiniz.

![Genel bakışın üstünde açık arama kutusu ve "opus" için bulunan modeller ile konuşmalar](assets/readme/palette-tr.webp)

### Limitlerinizi masaüstünde görün

Widget, her zaman üstte duran küçük bir penceredir ve varsayılan olarak ekranın sağ alt köşesinde durur. Onu istediğiniz yere sürükleyin. Sağ tıklayarak uygulamayı açabilir, **Widget'ı özelleştir…** ile ayarlara geçebilir, widget'ın saydamlığını, boyutunu ve konumunu değiştirebilirsiniz.

![Bugünkü token ve maliyeti, önbelleği ilk dolacak konuşmayı, iki Claude hesabı, Antigravity ve iki Codex hesabı için 5 saatlik limit halkaları ve haftalık yüzdelerle, bugünkü OpenCode kullanımıyla gösteren masaüstü widget'ı](assets/readme/widget-tr.webp)

**Göstergeler → Widget** sekmesi, widget'ın neleri gösterdiğini, yerleşimini, boyutunu, görünümünü, yazı tipini ve genel kısayolunu (**Ctrl+Alt+Shift+W**, macOS'te **⌃⌥⇧W**) canlı önizlemeyle değiştirmenizi sağlar.

![Göstergeler sayfasının Widget sekmesi: Claude ve Codex hesaplarını, OpenCode kullanımını ve önbelleğin kalan süresini de gösteren canlı önizleme ve widget'ın gösterebileceği öğelerin listesi](assets/readme/studio-tr.webp)

### Limitlerinizi menü çubuğunda ve görev çubuğunda görün

Uygulamanın simgesi Windows'ta saatin yanında, macOS'te menü çubuğunda, Linux'ta sistem tepsisinde durur. Simgeye tıklayınca kontrol paneli, sağ tıklayınca kısa bir menü açılır. Linux'ta tepsi tıklamaları bildirmediği için panel bu menüden açılır.

![Mac'te menü çubuğunun altında açık kontrol paneli: saatin yanında kullanım göstergesi ve Claude ile Codex limitlerini çubuk ve yüzdeyle gösteren, Claude'un haftalık limitinde uyarı işareti olan metin. Altında Claude ve Codex için 5 saatlik ve haftalık limit halkaları, bugünkü kullanım, OpenCode kullanımı, önbelleği ilk dolacak konuşma ve tazeleme düğmesi, Claude'un 5 saatlik limiti için tahmin ve dört düğme](assets/readme/panel-tr.webp)

Panelde seçtiğiniz kutucuklar görünür: limitler, tahminler, kullanım, canlı önbellekler, son tarama ve düğmeler. Kutucukları **Göstergeler → Menü çubuğu** sekmesinde (Windows ve Linux'ta **Görev çubuğu**) galeriden canlı önizlemeye sürükleyerek yerleştirin.

![Göstergeler sayfasının Görev çubuğu sekmesinde canlı önizleme: Claude logosunu Claude renginde bir karede gösteren simge ve altında Claude ve Codex limit halkaları, bugünkü kullanım, OpenCode kullanımı, canlı önbellekler, tahmin ve düğmeler içeren kontrol paneli. Yanında her hesabı içeren kutucuk galerisi](assets/readme/menubar-tr.webp)

Simge, uygulama simgesini, bir limitin yüzdesini, bir aracın logosunu ya da limit kadar dolan bir göstergeyi gösterebilir. Yüzde, logo ve gösterge, limit dolmaya yaklaşınca uyarı rengini alır. macOS ve Linux'ta simgenin yanına, seçtiğiniz limitler, tahminler ve kullanımla `Cl 5s ▰▰▱▱▱ %46` gibi bir metin de koyabilirsiniz. Windows, tepsi simgelerinin yanında metin göstermez.

![Mac'te Menü çubuğu sekmesinin metin ve simge ayarları: üç öğe, güncel değerleri, gösterim seçenekleri ve kullanım göstergesine ayarlı simge](assets/readme/trayoptions-tr.webp)

### Paylaşın, haftalık rapor alın ve verilerinizi yönetin

**Paylaş** sayfası özet kartlarını, PDF raporunu ve veri dışa aktarmayı üç sekmede bir araya getirir:

- **Özet kartları.** Bir gününüzü, haftanızı, ayınızı ya da yılınızı paylaşabileceğiniz bir görsele dönüştürür: özet, takvim, saatleriniz ya da yıl hikâyesi. Kartı dört boyutta PNG olarak kaydedin ya da kopyalayıp doğrudan bir gönderiye veya sohbete yapıştırın. Kartta yalnızca toplamlar, araç adları ve model adları yer alır; proje adları ya da yazdıklarınız asla yer almaz. **Kartta göster** ile tutarı, abonelik değerini, model adlarını ve daha fazlasını da kartın dışında bırakabilirsiniz.

![Paylaş Özet kartları sekmesi: token, tutar, günlük grafik, aktif günler, araç payları ve rozetlerle bir hikâye kartı, yanında kart, boyut, tema, vurgu rengi ve gösterilecekler seçenekleri](assets/readme/cards-tr.webp)

- **PDF raporu.** Bir haftayı, ayı ya da yılı A4 PDF olarak kaydeder. Özette toplamlar, günlük grafik, limitler, modeller, projeler ve en maliyetli konuşmalar yer alır. İsterseniz uygulama geçen haftanın özetini her hafta kendiliğinden kaydeder. Varsayılan yer, Belgeler klasörünüzdeki **AI Usage Tracker** klasörüdür.
- **Veri dışa aktarma.** Uygulamada seçili olan dönem ve filtreyle açılır, kaydetmeden önce kapsamı açık bir cümleyle gösterir ve CSV ya da JSON olarak dışa aktarır.

**Kalıcı arşiv ve veriler.** Araçlar eski kayıtlarını siler (Claude Code varsayılan olarak 30 gün sonra), ama uygulamanın içe aldığı her şey kendi arşivinde kalır. **Ayarlar → Gizlilik ve veriler** bölümünden tam SQLite arşivini yedekleyebilir, bir yedeği mevcut verilerle birleştirebilir, proje adlarını topluca gizleyebilir ve **Verileri sil** ile arşivdeki tüm kullanım kayıtlarını silebilirsiniz. Ayarlarınız kalır, araçların kendi kayıtlarına dokunulmaz.

**Fiyatlar.** API liste fiyatları uygulamayla birlikte [`config/pricing.json`](config/pricing.json) dosyasında gelir. Bu fiyatlar [Anthropic](https://platform.claude.com/docs/en/about-claude/pricing), [OpenAI](https://developers.openai.com/api/docs/pricing), [Google Gemini](https://ai.google.dev/gemini-api/docs/pricing) ve [Vertex AI](https://cloud.google.com/vertex-ai/generative-ai/pricing) resmi sayfalarından, OpenCode'un kullanabildiği modeller için de [DeepSeek](https://api-docs.deepseek.com/quick_start/pricing/), [Moonshot AI](https://platform.kimi.ai/docs/pricing/chat), [Z.ai](https://docs.z.ai/guides/overview/pricing), [Alibaba Cloud](https://www.alibabacloud.com/help/en/model-studio/model-pricing), [xAI](https://docs.x.ai/developers/pricing), [Mistral](https://docs.mistral.ai/inference/pricing) ve [MiniMax](https://platform.minimax.io/docs/guides/pricing-paygo) sayfalarından doğrulanmıştır. İlk kurulumu tamamladıktan sonra uygulama açılışta ve 12 saatte bir bu dosyanın daha yeni bir kopyasını GitHub'dan indirir. Böylece yeni modeller yeni sürümü beklemeden fiyatlanır. Bunu **Ayarlar → Fiyatlar → Fiyat listesini güncel tut** ile kapatabilirsiniz. Fiyatı bilinmeyen bir model hiçbir zaman tahmini bir fiyatla hesaplanmaz. **Ayarlar → Fiyatlar** bölümünden siz bir fiyat girene kadar maliyete eklenmez.

### Kullanımınızı komut satırından alın

`ai-usage-tracker --json`, uygulamanın gösterdiği kullanımı ve limitleri JSON olarak yazar. Bunu betiklerinize ya da Raycast, tmux, SketchyBar gibi araçlara bağlayabilirsiniz. Varsayılan dönem bugündür. Başka bir dönem için `--period` ile birlikte `7d`, `30d`, `3m`, `6m`, `1y` ya da `all` yazın. Komut uygulamanın verilerini yalnızca okur. Uygulamanın açık olması gerekmez, ama rakamlar son tarama kadar günceldir.

```sh
ai-usage-tracker --json | jq '.limits[] | select(.window == "five_hour") | .used_pct'
```

Kurulumunuza uygun komutu ve tmux, SketchyBar, Raycast ve PowerShell için hazır betikleri **Ayarlar → Gizlilik ve veriler → Komut satırı** bölümünde bulursunuz.

## Desteklenen kaynaklar

| Kaynak | Okunan konum | Token | Limit | Not |
|---|---|---|---|---|
| **Claude Code** (CLI, VS Code, Claude masaüstü "Code", K2/T3 Code) | `$CLAUDE_CONFIG_DIR` ya da `~/.claude/projects/**/*.jsonl`, ayrıca K2/T3 Code'un `~/.k2` ve `~/.t3` altındaki yönetilen Claude klasörleri (`userdata` ve `dev`) | **Kesin** | Yalnızca limit dolduğunda | Yardımcı arka plan çağrıları bu kayıtlarda yer almaz |
| **Cowork işleri** (Claude masaüstü) | *Claude klasörü*`/local-agent-mode-sessions/**` | **Kesin** | **Kesin %** (5 sa / 7 gün) | Yalnızca bilgisayarınızda çalışan işler. Bulut işleri limitlerinize dahil edilir ama token sayıları bilgisayarınızda tutulmaz |
| **Claude masaüstü: plan kullanımı** | *Claude klasörü*`/plan-usage-history.json` | Yok | **Kesin %** | Sohbet token'ları yerelde tutulmaz |
| **Codex** (CLI, masaüstü ve K2/T3 Code) | `$CODEX_HOME` ya da `~/.codex/{sessions,archived_sessions}`, ayrıca ayrı K2/T3 Code gölge klasörleri | **Kesin** | **Kesin %** (her istekte) | Sıkıştırılmış konuşmalar (`.jsonl.zst`) da okunur |
| **Antigravity** (uygulama, IDE, `agy` CLI ve K2/T3 Code) | `~/.gemini/{antigravity,antigravity-ide,antigravity-cli}/conversations/*.db` ya da `$ANTIGRAVITY_APP_DATA_DIR`, ayrıca K2/T3 Code'un `~/.k2` ve `~/.t3` altındaki `providers/antigravity/*/antigravity-acp/conversations/*.db` klasörleri (`~/.k2` ve `~/.t3` yerine `$T3CODE_HOME` de olabilir) | **Kesin** | **Yakalanan %** (`agy` ile) | Bir kopya okunur, Antigravity'nin dosyalarına dokunulmaz |
| **OpenCode** | `$XDG_DATA_HOME/opencode` ya da `~/.local/share/opencode` (Windows'ta da): `opencode.db`, ya da `$OPENCODE_DB` | **Kesin** | Yok | Modeli yapan şirketin API fiyatıyla hesaplanır ve hiçbir planın değerine eklenmez. 1.3.16'dan eski sürümlerle yapılan konuşmalar sayılmaz |
| ChatGPT masaüstü | Hiçbir şey | Yok | Yok | Yalnızca algılanır |

`~` kullanıcı klasörünüzdür (Windows'ta `%USERPROFILE%`). *Claude klasörü* Windows'ta `%APPDATA%\Claude`, macOS'te `~/Library/Application Support/Claude` klasörüdür. Claude masaüstü uygulamasının Linux sürümü yoktur.

## Kurulum

[Son sürümden](../../releases/latest) sisteminize uygun dosyayı indirin. İlk açılışta bilgisayarınızda bulunan araçlar seçili olarak listelenir. İstemediğinizi kapatıp **Takibi başlat**'a basın. Siz onay vermeden hiçbir kayıt okunmaz.

### Windows

Windows 10 ve 11. `AI-Usage-Tracker_x.y.z_x64-setup.exe` dosyasını çalıştırın. Kurulum yalnızca sizin kullanıcı hesabınıza yapılır (`%LOCALAPPDATA%\AI Usage Tracker`), yönetici yetkisi istemez ve Windows 10'da eksikse WebView2'yi de yükler.

> **SmartScreen uyarısı.** Kurulum dosyası kod imzası taşımadığı için Windows "Bilinmeyen yayımcı" uyarısı gösterebilir. Bu durumda **Ek bilgi → Yine de çalıştır**'ı seçin.

**Kaldırma.** Windows'ta **Ayarlar → Uygulamalar** bölümünü kullanın. Kaldırıcı, "Windows ile başlat" kaydı dahil [Uygulamanın bilgisayarınızda değiştirdikleri](#uygulamanın-bilgisayarınızda-değiştirdikleri) altındaki her değişikliği geri alır. "Uygulama verilerini sil" kutusunu işaretlerseniz `%LOCALAPPDATA%\AIUsageTracker` klasörü de silinir.

### macOS

macOS 11 ve sonrası, Apple Silicon ve Intel Mac'lerde. `AI-Usage-Tracker_x.y.z_universal.dmg` dosyasını açın ve **AI Usage Tracker**'ı **Uygulamalar** klasörüne sürükleyin. Uygulama Apple tarafından imzalanıp onaylandığı (notarize) için uyarı göstermeden açılır.

Uygulamayı disk görüntüsünden değil, Uygulamalar klasöründen çalıştırın. Disk görüntüsünden açılan kopya bilgisayar açılışında başlayamaz, Claude Code durum satırını koruyamaz ve kendini güncelleyemez. Uygulama yalnızca penceresi açıkken Dock'ta ve ⌘Tab listesinde görünür. Hiç görünmesini istemiyorsanız **Ayarlar → Genel → Dock'ta göster** seçeneğini kapatın.

**Kaldırma.** macOS'te kaldırıcı olmadığı için önce uygulamanın değişikliklerini geri alın:

1. **Kaynaklar → Canlı yakalama** bölümünde ve **Ayarlar → Genel → Bilgisayar açılınca başlat** seçeneğinde açtıklarınızı kapatın.
2. **Otomasyonlar** sayfasındaki **Limit sıfırlanınca devam et**, **Limit dolmadan devir notu** ve **Önbellek tazeleme** anahtarlarını kapatın.
3. Uygulamayı Çöp Sepeti'ne sürükleyin. Verileriniz siz silene kadar `~/Library/Application Support/AIUsageTracker` klasöründe kalır.

### Linux

Debian 12, Ubuntu 22.04 ve sonrası, Fedora, openSUSE ve WebKitGTK 4.1 bulunan diğer x86_64 dağıtımlarda çalışır.

- **Debian, Ubuntu, Mint:** `sudo apt install ./AI-Usage-Tracker_x.y.z_x86_64.deb`
- **Fedora:** `sudo dnf install ./AI-Usage-Tracker_x.y.z_x86_64.rpm`
- **openSUSE:** Paketler GPG imzası taşımadığı için `sudo zypper install --allow-unsigned-rpm ./AI-Usage-Tracker_x.y.z_x86_64.rpm` komutunu çalıştırın. Önce dosyayı `SHA256SUMS` ile doğrulayabilirsiniz (bkz. [Dosyanın doğruluğunu kontrol edin](#dosyanın-doğruluğunu-kontrol-edin)).
- **Her dağıtım:** `AI-Usage-Tracker_x.y.z_x86_64.AppImage` dosyasını çalıştırılabilir yapın (`chmod +x`) ve açın. Açılmazsa FUSE 3'ü kurun (Debian ve Ubuntu'da `sudo apt install fuse3`) ya da dosyayı `APPIMAGE_EXTRACT_AND_RUN=1 ./AI-Usage-Tracker_x.y.z_x86_64.AppImage` ile başlatın.

Uygulama üç biçimde de kendini günceller. `.deb` ve `.rpm` için sisteminiz parolanızı sorar.

**GNOME'da tepsi simgesi.** GNOME tepsi simgelerini yalnızca AppIndicator eklentisiyle gösterir. Ubuntu'da bu eklenti hazır gelir. Diğer GNOME sistemlerinde "AppIndicator and KStatusNotifierItem Support" eklentisini kurun.

**Widget kısayolu.** KDE Plasma ve GNOME'da, Wayland'de de, hangi programda olursanız olun çalışır. GNOME 47 ve öncesinde uygulama bunun için bir GNOME özel kısayolu ekler. Sway ya da Hyprland kullanıyorsanız `ai-usage-tracker --toggle-widget` komutuna kendiniz bir tuş atayın. Örneğin Sway'de `bindsym Ctrl+Alt+Shift+w exec ai-usage-tracker --toggle-widget`, Hyprland'de `bind = CTRL ALT SHIFT, W, exec, ai-usage-tracker --toggle-widget` kullanabilirsiniz.

**Kaldırma.** `sudo apt remove ai-usage-tracker` ya da `sudo dnf remove ai-usage-tracker` komutunu çalıştırın. Paket kaldırılınca, uygulamayı varsayılan klasörlerle (`~/.local/share` ve `~/.config`) kullanan her kullanıcı için Claude Code ve Codex ayarlarındaki değişiklikler ve bilgisayar açılışında başlatma kaydı geri alınır. AppImage kullanıyorsanız macOS kaldırma adımlarının ilk ikisini uygulayın, sonra dosyayı silin. Verileriniz siz silene kadar `~/.local/share/AIUsageTracker` klasöründe kalır. GNOME'da widget kısayolunu da **Göstergeler → Widget** sekmesinden ya da sonradan GNOME'un klavye ayarlarından kaldırın.

### Dosyanın doğruluğunu kontrol edin

Her sürümde, her dosyanın sağlama değerini içeren bir `SHA256SUMS` dosyası bulunur. Bu dosyayı indirdiğiniz dosyanın yanına koyup şu komutu çalıştırın:

- **Linux:** `sha256sum -c SHA256SUMS --ignore-missing`
- **macOS:** `shasum -a 256 -c SHA256SUMS --ignore-missing`
- **Windows (PowerShell):** `Get-FileHash .\AI-Usage-Tracker_x.y.z_x64-setup.exe` komutunun verdiği değeri `SHA256SUMS` içindeki ilgili satırla karşılaştırın.

## Gizlilik

> **Prompt ve yanıtlarınız arşive alınmaz.** Uygulama kayıtlardan yalnızca token sayısı, model ve zaman gibi bilgileri alır. Prompt ve yanıt metinleri arşive kaydedilmez, kullanım verileriniz bilgisayarınızdan çıkmaz ve uygulamada telemetri yoktur.

- **Okunanlar:** zaman damgası, model, çaba düzeyi, proje klasörü, git dalı, konuşma kimliği, alt ajan adı, her istemin gönderildiği an ve türü (metni asla), token sayıları, araç çağrılarının adı ve sonucu (girdisi ya da çıktısı asla) ve limit yüzdeleri. Önbellek listesi ile önbellek ve limit bildirimleri ayrıca konuşmanın Claude Code'daki ya da Claude uygulamasındaki adını gösterir. Bu ad konuşmanın kaydının sonundan okunur ve hiç saklanmaz. Proje adlarını gizlerseniz bu ad da gizlenir.
- **Saklananlar:** yalnızca bu değerler, uygulamanın veri klasöründeki `tracker.db` (SQLite) dosyasında: Windows'ta `%LOCALAPPDATA%\AIUsageTracker`, macOS'te `~/Library/Application Support/AIUsageTracker`, Linux'ta `~/.local/share/AIUsageTracker`. Proje adlarını gizleyebilirsiniz, gizlenen adlar dışa aktarımlarda da maskelenir.
- **Hiçbir zaman tutulmayanlar:** prompt ve yanıtlar, dosya içerikleri, kimlik bilgileri ve erişim token'ları. Uygulama, araçların kimlik bilgisi dosyalarını okumaz.
- **Hesaplar:** Uygulama hesapları ayırt etmek için Codex hesap kimliğinin ve Claude planının bağlı olduğu kuruluş kimliğinin yalnızca geri çözülemeyen bir özetini saklar. Claude'da yalnızca bu kimliği okur: `~/.claude.json` dosyasından, telemetri kayıtlarından ve Claude masaüstünün Code sekmesindeki konuşma listesinden. Hesap adları sizin verdiğiniz adlardır ve e-posta adresi hiç okunmaz.
- **Antigravity ve OpenCode:** İkisi de sohbet metnini bir veri tabanında tutar. Uygulama Antigravity'ninkini yalnızca sizin açabildiğiniz geçici bir kopyadan okur ve kopyayı hemen siler. OpenCode'unkini salt okunur açar. İkisinden de yalnızca sayıları ve meta verileri alır.
- **İnternet bağlantısı:** Uygulamanın kendisi internete yalnızca güncelleme ve yeni fiyat listesi denetimi için bağlanır. Her denetim tek bir dosya indirir ve hiçbir veri göndermez. Limit okumaları kendi Claude Code, Codex ve Antigravity CLI kurulumunuzu çalıştırır ve bu araçlar limitlerinizi kendi servislerinden sorar. Uygulama bu okumalarda Claude Code'un telemetrisini ve Codex'in analitiğini kapatır. Uygulamadan kurduğunuz bir araç, üreticisinin sitesinden gelir.
- **Pencere zamanlayıcı:** Açıksa seçtiğiniz her gün kendi Claude Code'unuzu bir kez çalıştırıp tek küçük bir istek gönderir. Bu çalıştırmada Claude Code'un telemetrisi, hata bildirimi, MCP sunucuları ve hook'ları kapalıdır.

### Uygulamanın bilgisayarınızda değiştirdikleri

Uygulama, Claude Code ve Codex dosyalarını yalnızca siz bir özelliği açınca değiştirir ve bir hook eklemeden önce size sorar. `~/.claude/settings.json` dosyasının her değişiklikten önce yedeğini alır. Bir özelliği kapattığınızda yalnızca uygulamanın yazdıkları çıkarılır, sizin değişiklikleriniz korunur.

| Özellik | Ne ekler | Nasıl kaldırılır |
|---|---|---|
| **Önbellek tazeleme** | `~/.claude/settings.json` dosyasına bir hook | **Otomasyonlar** sayfasındaki anahtarı kapatın |
| **Limit sıfırlanınca devam et** | `~/.claude/settings.json` dosyasına bir hook | **Otomasyonlar** sayfasındaki anahtarı kapatın |
| **Limit dolmadan devir notu** (Claude Code) | `~/.claude/settings.json` dosyasına bir hook ve yalnızca uygulamanın not klasörü için bir yazma izni. Hook her konuşmanın başına kısa bir cümle ekler | **Otomasyonlar** sayfasındaki anahtarı kapatın |
| **Limit dolmadan devir notu** (Codex) | `~/.codex/hooks.json` dosyasına (ve kendi `hooks.json` dosyasını kullanan ek ya da K2/T3 Code Codex klasörlerine) bir hook. Codex bu hook'u bir kez onaylamanızı ister. Codex'in `config.toml` dosyasına dokunulmaz | Kartta Codex'i ya da **Otomasyonlar**'daki anahtarın tamamını kapatın |
| **Claude Code durum satırı köprüsü** | `~/.claude/settings.json` dosyasındaki `statusLine` alanı. Mevcut durum satırınız çalışmaya devam eder | **Kaynaklar → Canlı yakalama** bölümünden kapatın |
| **Yerel telemetri alıcısı** | `~/.claude/settings.json` dosyasındaki `env` bloğuna log dışa aktarma değişkenleri | **Kaynaklar → Canlı yakalama** bölümünden kapatın |
| **Bilgisayar açılınca başlat** | Uygulama için bir açılış kaydı | **Ayarlar → Genel → Bilgisayar açılınca başlat** seçeneğini kapatın |
| **Widget kısayolu** (GNOME 47 ve öncesi, Wayland'de) | Widget tuşu için kendiliğinden eklenen bir GNOME özel kısayolu | **Göstergeler → Widget** sekmesinden kaldırın |

Bir hook dosyada birkaç olayın altında görünebilir, her seferinde uygulamanın kendi komutuyla. Önbellek tazeleme ve limit hook'ları konuşmayı hiç okumaz. Limit ve devir notu hook'larının konuşmaya eklediği mesajlar uygulamanın içinde sabittir. Codex hook'u konuşmanın kendi Codex kaydının sonunu okur ve yalnızca limit satırlarını alır. Codex notunu geçici klasörde yalnızca sizin açabileceğiniz bir klasöre yazar, uygulama da onu kendi veri klasörüne taşır. Uygulama devir notlarını okumaz, yalnızca açar ya da yolunu devam ettiğiniz araca verir.

Windows kaldırıcısı ve Linux paketinin kaldırılması, GNOME kısayolu dışında bu değişiklikleri geri alır. Güncellemeler bunlara dokunmaz. macOS'te ve AppImage'da uygulamayı silmeden önce bunları kapatın.

### Canlı yakalama

**Kaynaklar → Canlı yakalama** bölümünde beş anahtar bulunur. Üç limit okuması varsayılan olarak açıktır. Bunlar hiçbir dosyayı değiştirmez, modele istek göndermez ve yalnızca kendi girişinizi kullanır. Claude Code'un ayarlarını değiştiren iki yöntem varsayılan olarak kapalıdır ve açılmadan önce beş soruluk onay paneli gösterir.

![Canlı yakalama paneli: beş anahtar, durumları ve açılır ayrıntılar](assets/readme/capture-tr.webp)

| Yöntem | Ne yapar | Ne gerekir |
|---|---|---|
| **Claude limit okuma** | Claude'u kullanırken limitlerinizi 5 dakikada bir Claude Code'un kendi kullanım sorgusuyla, varsayılan, ek ve K2/T3 Code Claude klasörlerinizde okur. Claude masaüstü, Cowork ve web kullanımı da yansır | Claude Code'da Pro, Max ya da Ultra hesabıyla giriş (`claude` → `/login`) |
| **Codex limit okuma** | Limitlerinizi Codex'in resmi arayüzüyle 5 dakikada bir ya da **Sıklık** alanında seçtiğiniz aralıkla, varsayılan, ek ve ayrı K2/T3 Code Codex klasörlerinizde okur | Giriş yapılmış Codex |
| **Antigravity limit okuma** | Gemini ve Claude/GPT limitlerini `agy` aracının `/usage` komutuyla 5 dakikada bir ya da seçtiğiniz aralıkla, `agy` hangi hesapla giriş yaptıysa onun için okur | Antigravity CLI (`agy`). Antigravity uygulaması ve IDE bu okumayı yapamaz |
| **Claude Code durum satırı köprüsü** | Claude Code'un resmi `statusLine` verisinden limitleri ve önbellek yeniden yazmalarını kaydeder. İsterseniz durum satırınıza önbelleğin süresini ve konuşmanın maliyetini de ekler | Terminalde Pro, Max ya da Ultra hesaplı Claude Code. Claude masaüstündeki Code sekmesi durum satırı çalıştırmaz |
| **Yerel telemetri alıcısı** | Claude Code'un resmi telemetrisinden her isteğin token sayılarını, modelini ve çaba düzeyini, bir de Claude hesabını alır. Kayıtlarda olmayan yardımcı çağrıları da yakalar. Yalnızca `127.0.0.1` adresini dinler, bu kuruluma özel bir anahtar kullanır ve prompt kaydını hiçbir zaman açmaz | Claude Code |

Limit okuma için gereken araç kurulu değilse kartında **Kur** düğmesi çıkar. Bu düğme üreticinin kendi kurulum betiğini kullanır (`claude.ai/install`, `chatgpt.com/codex/install` ya da `antigravity.google/cli/install`). Araçta giriş yapılmamışsa kart nasıl giriş yapacağınızı gösterir. Kendi telemetri kurulumunuz varsa uygulama ona dokunmaz ve sizi uyarır.

## Nasıl çalışır

Her şey sizin bilgisayarınızda olur:

1. Yapay zekâ araçlarınız kullanım kayıtlarını zaten diske yazar.
2. Uygulama her kaydı kaldığı yerden okur ve yerel bir SQLite arşivinde yalnızca sayıları ve meta verileri tutar. Akış sırasındaki ara kayıtlar ile devam ettirilen ya da çatallanan konuşmalardaki tekrarlar bir kez sayılır.
3. Limit okumaları açıksa limit yüzdeleri bilgisayarınızdaki `claude`, `codex` ve `agy` üzerinden alınır.
4. Uygulama, widget, menü çubuğu ya da görev çubuğu simgesi ve PDF özet bu arşivi kullanır.

## Güncellemeler

İlk kurulumu tamamladıktan sonra uygulama açılışta ve 6 saatte bir yeni sürüm olup olmadığına bakar. Bunun için yalnızca küçük bir sürüm dosyası indirir ve hiçbir veri göndermez. Güncelleme yalnızca siz onayladıktan sonra ve imzası uygulamaya gömülü anahtarla eşleşirse kurulur. Denetimi **Ayarlar → Güncellemeler ve hakkında** bölümünden kapatabilirsiniz.

## Bilinen sınırlamalar

- **Claude Code toplamları** biraz düşük kalabilir, çünkü ana model dışındaki yardımcı çağrılar kayıtlarda yer almaz.
- **Masaüstü sohbetlerinin** (Claude ve ChatGPT) token sayıları yerelde bulunmaz.
- **Eski Codex kayıtları** hızlı katmanı içermez, bu yüzden o isteklerde standart fiyat kullanılır.
- **Eski Antigravity konuşmaları** okunmaz. Antigravity'nin eski sürümleri bunları şifreli `.pb` dosyaları olarak saklıyordu.
- **Antigravity limitleri** tek hesap için okunur: `agy` CLI'da giriş yaptığınız hesap. K2/T3 Code profillerinizin kullanımı yine sayılır, ama bu profillerdeki farklı Google hesaplarının limitleri gösterilmez.
- **Google AI plan fiyatları** ülkeye ve kampanyaya göre değiştiği için Antigravity planınızın ücretini kendiniz girersiniz.
- **OpenCode** maliyeti, modeli yapan şirketin API fiyatıdır. OpenRouter, GitHub Copilot ya da OpenCode Zen'in aldığı ücret değildir. Üretici fiyatı olmayan model maliyete girmez.
- **Kayıt biçimleri** resmi olarak belgelenmiş değildir ve değişebilir. Uygulama bilmediği alanları atlar ve tanıyamadığı dosyaları **Kaynaklar** ekranında listeler.

## Kaynaktan derleme

Rust 1.99+ ve Node 22.12+ gerekir. Bunlara ek olarak Windows'ta Visual Studio Build Tools (C++), macOS'te Xcode Command Line Tools, Linux'ta WebKitGTK 4.1 ve geliştirme dosyaları gerekir (Debian ve Ubuntu'da `sudo apt install libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev`).

```bash
npm --prefix ui install
cargo test -p tracker-core
npx --prefix ui tauri dev
npm --prefix ui run release
```

Yalnızca `npm --prefix ui run dev` komutunu çalıştırırsanız panel tarayıcıda örnek verilerle açılır. Hata bildirimlerinizi ve pull request'lerinizi bekliyorum.

## Kod imzalama politikası

Bkz. [CODE_SIGNING.md](CODE_SIGNING.md).

## Lisans

[Apache-2.0](LICENSE)
