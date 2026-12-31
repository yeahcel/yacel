# Yapay zekânın daha hızlı ve daha hatasız kod yazacağı sistem: araştırma ve uygulama planı

- **Çalışma adı:** Yacel (dosya uzantısı `.ycl`). Depo adından geldi, değiştirilebilir.
- **Tarih:** 30 Aralık 2026
- **Durum:** Faz 0 aracının ilk sürümü çalışıyor (`crates/yacel`, kullanımı README'de, ölçümleri Ek B.6'da). İlk agent deneyinde araç hız kazandırmadı: 11 görevde iki kol da her şeyi çözdü, araçlı kol %17 daha uzun sürdü (Ek B.9). Derleyici henüz yok. Bu belgedeki dil örnekleri yalnızca sözdizimi açısından sınandı.

Metindeki iddiaların dayanağı şöyle işaretli:

| İşaret | Anlamı |
|---|---|
| [K1], [K2]… | Yayımlanmış kaynak, listesi Ek C'de |
| **[Ölçüm]** | Bu plan için yapılan yerel ölçüm, yöntemi Ek B'de |
| **[Model]** | Yayımlanmış verilerden yapılan hesap, deney sonucu değil (Ek B.4) |
| **[Karar]** | Kanıta dayanan ama benim yaptığım tasarım seçimi |
| **[Varsayım]** | Henüz sınanmamış, 13. bölümdeki kapılarda sınanacak |

---

## 1. Kısa cevap

**Hedef:** Yapay zekânın doğru sonuca daha kısa sürede ulaştığı ve yanlış kodu "bitti" diye teslim etmediği bir sistem. Sistem dört parçadan oluşur: dil, denetim zinciri, agent araçları ve hızlı çalışan derleyici.

**Mümkün mü?** Evet. Gereken parçalar ayrı ayrı kanıtlanmış durumda. Kanıtlanmamış olan, birlikte kullanıldıklarında bugünkü dillerden daha iyi sonuç verecekleri. Agent'lar için dil tasarlayan 83 proje kayıtlı [K1]. İncelediğim yedisinden yalnızca Vera başarı oranı yayımlamış, orada da TypeScript az farkla önde [K2].

**En önemli dört bulgu:**

1. **Tipler tek başına yetmiyor.** On dili karşılaştıran bir çalışmada tipli ve dinamik dillerin çözme oranı aynı çıkmış: %65 [K21]. Yerel deneyimde tip denetimi, bilerek bozulmuş 102 koddan yalnızca %10'unu yakaladı **[Ölçüm]**.
2. **Asıl tehlike sessiz hata.** Testleri geçen agent yamalarının %29,6'sı geliştiricinin çözümünden farklı davranıyor [K24]. Bunların hepsi hata değil, ama kimse farkı görmüyor.
3. **Davranışı denetlemek işe yarıyor.** Aynı deneyde örnek testler hataların %84'ünü, genel kurallarla (özellik) denetim %99'unu yakaladı **[Ölçüm]**.
4. **Hızın anahtarı derleyici değil, tur sayısı ve bekleme.** Tipik hata düzeltme görevlerinde araçlar sürenin yaklaşık %35'ini alıyor. Kalanın büyük kısmı modelin yazması [K23].

**Bu yüzden sistemin merkezinde yeni sözdizimi değil, "yaz, kanıtla, karşılaştır" döngüsü var.** Yeni dilin gerekçesi de bu: Etkileri ve belleği denetleyen bir dilde kod güvenle çok kez çalıştırılabilir, sonuç saklanabilir, eski ve yeni sürüm otomatik karşılaştırılabilir. Bugünkü dillerde araçlar bir fonksiyonun dosyaya veya ağa dokunup dokunmadığını kesin bilemez.

**Önerim:** Önce denetim zincirini Rust üzerinde kur ve ölç. Paralelde küçük bir Yacel yorumlayıcısıyla modellerin dili belgeden öğrenip öğrenemediğini sına. İki sonuç da olumluysa derleyiciye geç. Her aşamanın bir durdurma ölçütü var (13. bölüm).

---

## 2. Süre ve hata nereden geliyor?

### 2.1 Süre

| Bulgu | Değer | Kaynak |
|---|---|---|
| Araçların süredeki payı, SWE-bench Verified | %35 | [K23], özetten |
| Araçların süredeki payı, Terminal-Bench 2.0 | %40 | [K23], özetten |
| Araçların süredeki payı, bilimsel hesap görevleri | %54–73 | [K28], özetten |
| Tek araç çağrısının ortanca süresi, SWE-bench Verified | 2,1 s | [K23] |
| Sonraki araç çağrısını tahmin edip önden çalıştırmak | 1,31 kat hızlanma | [K23] |
| Okuma işlemlerinin token payı | %76,1 | [K4] |
| Rust'ta düzenleme sonrası `cargo check`, 66 bin satır | ~0,5 s | **[Ölçüm]** |
| Rust'ta düzenleme sonrası tek modül testi | ~1,0 s | **[Ölçüm]** |

%35/%65 dağılımından çıkan hesap **[Model]**:

| Değişiklik | Toplam süre |
|---|---|
| Bütün araçlar 5 kat hızlanır | −%28 |
| Tur sayısı %25 azalır | −%25 |
| İkisinin ılımlı bileşimi: tur −%25, araçlar 2 kat hızlı | −%38 |

Buradan çıkan sonuç: Yalnızca hızlı bir derleyici yazmak yetmez, çünkü ölçtüğüm Rust projesinde küçük bir düzenlemenin denetimi zaten bir saniyenin altında. Kazanç, turu azaltmakta ve araçları modelle **aynı anda** çalıştırmakta.

### 2.2 Hata

| Bulgu | Değer | Kaynak |
|---|---|---|
| Testleri geçip geliştirici çözümünden farklı davranan yama | %29,6 | [K24] |
| Testleri geçip tam test paketinde kalan yama | %7,8 | [K24] |
| Çözme oranı, tipli ve dinamik diller | %65 ve %65 | [K21] |
| Kısa yerine ayrıntılı tip hatası, küçük model | %41,7 → %52,8 düzeltme | [K22], özetten |
| Kısa yerine ayrıntılı tip hatası, Haiku 4.5 | %93,3 → %95,7 düzeltme | [K22], özetten |
| Özellik tabanlı geri bildirim, test tabanlı yönteme göre | +1,3 ile +7,9 puan (HumanEval) | [K25] |
| Örnek test + özellik testi birlikte | 16 hatanın 13'ü (tek başına 11'er) | [K26] |

Yakalanması en kolay hatalar da belli. Derlenen dört dilde en sık derleme hatası eksik içe aktarma ve uyumsuz parametre tipi, en sık çalışma hatalarından biri sınır dışı erişim. Rust derleme hatalarının %16,7'si sahiplik ve lifetime kaynaklı [K27].

### 2.3 Yerel deney: hangi denetim neyi yakalıyor?

Altı küçük fonksiyona 102 tek değişikliklik hata yerleştirildi (yanlış karşılaştırma, bir eksik sınır, silinmiş satır, ters argüman gibi):

| Denetim | Yakalanan |
|---|---|
| Tip denetimi (`mypy --strict`) | %10 |
| Otomatik rastgele girdi, yalnız "çökme veya takılma" ölçütü | %28 |
| Fonksiyon başına 2–3 örnek test | %84 |
| Tip + örnek test | %85 |
| Özellik testleri | %99 |
| Eski sürümle karşılaştırma | %99 |

Kaçan tek değişiklik `max(a, b)` yerine `max(b, a)`, yani gerçekte hata değil. **Tip ve örnek test birlikteyken bile gerçek hataların yaklaşık yedide biri (101'de 14) sessizce geçiyor.**

Sonucu olduğundan güçlü okumamak gerekir. Fonksiyonlar küçük, hatalar yapay, özellikleri de doğru cevabı bilerek ben yazdım. Agent'ın yazacağı özellikler daha zayıf olur. [K26]'da tek başına özellik testi, örnek testten iyi çıkmamış, birlikte iyi çıkmışlar.

### 2.4 Araç çıktısı ve güvenlik denetimi ölçümleri

**Gövdesiz okuma.** Beş gerçek Rust kütüphanesinde (2,06 milyon token) imza ve tipler kaynağın yalnızca **%16,6'sı**. Agent'a önce bunları göstermek okumayı hızlandırır.

**Tanı biçimi.** Beş hatalı aynı Rust dosyası: `rustc` ham JSON 6.037, insan biçimi 765, düzeltme önerisini koruyan sıkı metin 148 token. Kısaltırken bilgi atılmamalı. 2.2'deki veriler ayrıntılı hatanın daha iyi düzeltildiğini gösteriyor. Atılacak olan *tekrar*, bilgi değil.

**Güvenlik denetiminin hız bedeli** (Rust, `-O3`, denetimsiz koda oranla):

| Durum | Oran |
|---|---|
| Matris çarpımı, her erişimde sınır denetimi | 1,11 |
| Matris çarpımı, denetim döngü dışına alınmış | 0,95–0,96 |
| Histogram, sınır + taşma denetimi | 1,21–1,31 |
| Yalnız toplama döngüsü, taşma denetimi | 1,5 (en kötü durum) |
| Graf gezme, `Pool` + kuşaklı `Id` | 1,06–1,08 |
| Graf gezme, referans sayımı (`Rc<RefCell>`) | 1,18–1,24 |
| Bellek düzeni: AoS / SoA | 3,0–3,2 |

**Doğru bellek düzeni 3 kat kazandırırken güvenlik denetimleri çoğu yerde %5–30 kaybettiriyor.** Dil, düzeni kolayca değiştirmeye izin verirse güvenliğin bedelini fazlasıyla geri alabilir.

---

## 3. Mevcut girişimler

| Proje | Yaklaşım | Hedef | Agent başarı kanıtı |
|---|---|---|---|
| Vera [K2] | Zorunlu sözleşme, SMT kanıtı, değişken adı yok | WebAssembly | 60 problem: Vera %98,7, Python %96,7, TypeScript %99,7. Kendi ölçümleri, model başına tek koşu |
| Zero (zerolang) [K5] | JSON tanı, açık yetenekler, yerel ikili | Yerel, Wasm | Bulamadım. Projenin kimliği de değişiyor: Mayıs 2026'da sistem dili olarak tanıtıldı, okuduğum README ise "dil değil, makine kodu araç seti" diyor |
| MoonBit [K1] | Semantik örnekleyici, olgun araç zinciri | Wasm, JS, yerel | Katalogda sayı yok |
| NanoLang [K1] | Her fonksiyona zorunlu test | C, Wasm, LLVM | Yok |
| Magpie [K1] | SSA'yı doğrudan yüzey dili yapmak | LLVM | Yok. Kendi beyanı: işlem başına ~2,3 kat token |
| Codong [K1] | Her işin tek yolu | Go üzerinden yerel | Yalnız token sayısı, tek görev |
| Edict [K1] | Sözdizimi yok, doğrudan JSON AST | Wasm | Yok |

Bundan üç sonuç çıkıyor:

- **Alan kalabalık.** "Agent için dil" fikri tek başına ayırt edici değil.
- **Boş görünen yer:** yerel hız, algoritmadan ayrı optimizasyon ve *sessiz hatayı ve süreyi* bağımsız ölçen bir karşılaştırma. Yukarıdaki yedi projede üçünü birlikte görmedim. Kalan 76'sını incelemedim, bu Faz 0'da doğrulanacak.
- **Olumlu işaret:** Vera'nın eğitim verisi yok. Buna rağmen güncel modeller dili yalnızca belgesinden kullanıp %98,7'ye ulaşıyor. Bu ölçüm küçük ve doygun, ama öğrenmenin imkânsız olmadığını gösteriyor.

Karşı kanıt da var. Daha eski modeller, hiç kaynağı olmayan dillerde (Gleam, MoonBit) zor fonksiyonlarda **%0–1** başarıda kalmış, örnek ve belge eklemek sınırlı iyileştirmiş [K6]. O deneyde derleyici geri bildirimi yoktu. Öğrenilebilirlik bu yüzden en büyük risk ve ilk sınanacak şey.

---

## 4. Stratejik seçenekler

| Seçenek | Artısı | Eksisi |
|---|---|---|
| A. Yalnız araç zinciri (Rust, Go, TS üzerinde) | Öğrenme bedeli yok, hemen kullanılır | Dilin anlamı değişmediği için çözümlemeler sınırlı kalır |
| B. Mevcut dilin lehçesi | Ekosistem kısmen gelir | Ana dilin karmaşıklığı da gelir, üst akıma bağımlılık |
| C. Sıfırdan dil | Anlam araçlara göre seçilir | Ekosistem ve eğitim verisi yok |

**[Karar] Önce A, sonra C.** A tek başına değerli bir ürün olur ve C'nin karşılaştırma tabanını oluşturur. Araçların çekirdeği iki yolda da kullanılır. B'yi önermiyorum, çünkü iki tarafın da zayıflığını alıyor.

---

## 5. Sistemin çekirdeği: yaz, kanıtla, karşılaştır

### 5.1 Denetim merdiveni

Her değişiklik aşağıdaki basamaklardan geçer. Ucuz olan önce çalışır, ilk hatada durulur:

| # | Basamak | Yakaladığı | Agent'tan istenen |
|---|---|---|---|
| 0 | Otomatik düzeltme | Yabancı sözdizimi, eksik içe aktarma, biçim | Hiçbir şey, tur harcanmaz |
| 1 | Derleme | Tip, null, eksik `match` kolu, bellek, veri yarışı, izinsiz etki | Hiçbir şey |
| 2 | Otomatik rastgele girdi | Çökme, takılma, bildirilmemiş hata | Hiçbir şey, girdiler tipten üretilir |
| 3 | Eski sürümle karşılaştırma | İstenmeden değişen davranış | Farkı onaylamak veya düzeltmek |
| 4 | Örnek testler ve özellikler | Yanlış mantık | Kuralı yazmak |
| 5 | Sözleşme kanıtı (SMT) | Bütün girdiler için hata | İsteğe bağlı |
| 6 | Test gücü denetimi | Zayıf test | Yakalanmayan bozulmaya test eklemek |

6. basamak, 2.3'teki deneyin otomatik hâlidir: Sistem kodu bilerek bozar, testler fark etmezse testin zayıf olduğunu söyler.

### 5.2 Davranış farkı

En ayırt edici özellik bu. `yacel apply`, değişen her saf fonksiyonun eski ve yeni sürümünü aynı girdilerle çalıştırır ve farkı gösterir (tasarım örneği, gerçek çıktı değil):

```text
shop.order_total  300 girdi, 2 davranış farkı
  lines=[]                    önce: fail EmptyOrder    sonra: 0
  lines=[(a,-1)] prices={a:5} önce: fail BadQuantity   sonra: -5
beklenen değişiklik mi? accept | fix
```

Agent "yalnızca yeniden düzenledim" diyorsa fark sıfır olmalıdır. [K24]'in sonradan bulduğu sorun böylece teslimden önce görünür. Etkisi olan fonksiyonlarda karşılaştırma, kaydedilmiş veya sahte etkilerle yapılır.

### 5.3 Kural ile kodu ayırmak

Kodu yazan model testi de yazınca aynı yanlış anlamayı ikisine birden taşıyabilir. [K25] da test üreticisinin kod üreticisiyle aynı eğilimleri paylaştığını belirtiyor. Bu yüzden:

- Örnekler ve özellikler koddan **önce** yazılır.
- `yacel spec lock` onları kilitler. Kodu yazan agent değiştirirse bu, incelemede en üstte görünür.
- Mümkünse kuralı ayrı bir agent veya insan yazar.

### 5.4 Kanıt raporu

"Bitti" demek yetmez. Her teslim neyin denetlendiğini ve **neyin denetlenmediğini** yazar (tasarım örneği):

```text
order_total   derleme ok | rastgele 300 ok | fark 0 | özellik 2/2 | test gücü 14/15
load_config   derleme ok | rastgele -     | fark ?  | özellik 0   | KANITSIZ: fs etkisi, test yok
```

Kanıtsız kod derlenir ama gizlenemez. Bir ekip isterse kanıtsız teslimi tümden kapatır.

### 5.5 Hızı artıran mekanizmalar

| Mekanizma | Nasıl hızlandırır | Dilden aldığı destek |
|---|---|---|
| Tek çağrıda düzenle + düzelt + denetle + test et (`apply`) | Tur azalır | Kesin otomatik düzeltmeler |
| Bağlamı hazır vermek (`ctx`) | Arama turları azalır | İmza hata, etki ve erişim biçimini söyler |
| Model yazarken denetlemeye başlamak | Bekleme model süresiyle örtüşür | Fonksiyon düzeyinde artımlı denetim |
| Sonraki denetimi önden çalıştırmak | Bekleme gizlenir | Etkisiz kod güvenle önden çalışır |
| Aynı anda birkaç aday denemek (`try`) | İlk doğru çözüm kazanır | Adaylar bellekte, birbirinden yalıtık |
| Test sonucunu saklamak | Aynı iş tekrar edilmez | Saf fonksiyonun sonucu içerik özetine bağlıdır |
| Belirlenimci testler | Kararsız test kovalanmaz | Saat ve rastgelelik etki olarak takılır |

Çok aday denemenin sınırı seçimdir. CodeMonkeys'te on adayın en az biri görevlerin %69,8'ini çözmüş, doğru adayı seçebilen sistem ise %57,4'te kalmış [K29]. Denetim merdiveni güçlendikçe bu fark kapanabilir. Yani **doğruluk yatırımı aynı zamanda hız yatırımıdır.**

### 5.6 Dil bunun için neden gerekli?

| Özellik | Bugünkü dillerde | Yacel'de |
|---|---|---|
| Fonksiyonun saf olduğunu bilmek | Çoğu dilde tahmin | İmzada kesin |
| Rastgele girdiyi güvenle çalıştırmak | Yan etki ve bellek hatası riski | Etki ve bellek güvenliği garantili |
| Eski ve yeni sürümü yan yana koşmak | Paylaşılan durum karışabilir | Değer anlamı, ortak değiştirilebilir durum yok |
| Aynı girdiye aynı sonuç | Saat, sıra ve rastgelelik sızar | Varsayılan |

**[Varsayım]** Bu farkların ölçülebilir kazanç getirdiği Faz 3'te sınanacak.

---

## 6. Tasarım ilkeleri

1. **Tanıdık yüzey, yeni anlam.** Sözdizimi Rust, TypeScript ve Go bilen bir modelin tahmin edeceği gibi olmalı. Yenilik anlam ve araçlarda olsun.
2. **Agent niyeti yazar, derleyici olguyu yazar.** Etkiler, hata kümeleri ve kopyalar derleyici tarafından hesaplanıp kaynağa işlenir. Agent bunları üretmek için token harcamaz ama okurken görür.
3. **Yerel akıl yürütme.** Bir fonksiyonu anlamak için imzasını ve gövdesini okumak yeter.
4. **Tek yazılış.** Biçimlendirici derleyicinin parçasıdır. Aynı programın tek bir kanonik metni olur.
5. **Her hata uygulanabilir olsun.** Kod, yer, neden ve mümkünse hazır düzeltme.
6. **Her çıktı eksiksiz ama tekrarsız olsun.** Karar için gereken bilgi atılmaz, tekrar atılır.
7. **Geliştirme ve yayın derlemesi aynı davransın.** Yalnız hız değişir.
8. **Doğruluk ile hız ayrı yerde dursun.** Optimizasyon sonucu değiştiremesin.
9. **Yeşil ışık değil, kanıt.** Sistem neyin denetlenmediğini de söyler.
10. **Metin asıl kaynaktır.** `git`, `grep` ve insan incelemesi çalışmaya devam eder.

Bilerek **yapılmayacaklar**:

| Yapılmayacak | Neden |
|---|---|
| JSON veya AST'yi kaynak biçimi yapmak | Metni uzatır, okumayı yavaşlatır. 2024 modelleri JSON içinde daha kötü kod yazmış [K7]. Yeni modellerde etki küçülmüş olabilir |
| Değişken adlarını kaldırmak | Adlar karıştırılınca çıktı tahmini 9,6–14,2 puan düşmüş [K8] |
| Girintiyi anlamlı yapmak | Agent'ların parça düzenlemesini zorlaştırıyor [K9] |
| Makro, aşırı yükleme, örtük dönüşüm, kalıtım | Yerel akıl yürütmeyi bozuyor |
| İçe aktarma takma adı, joker, yeniden dışa aktarma | `grep` ile bulunabilirliği bozuyor [K9] |
| Kısıtlı üretime (constrained decoding) bağımlı olmak | Eksik bir kısıtlayıcı doğruluğu %81'e kadar düşürebiliyor [K10]. Ayrıca her API özel gramer sunmuyor |

---

## 7. Dil tasarımı

### 7.1 Genel görünüm

```yacel
pub enum OrderError {
  EmptyOrder
  BadQuantity(sku: Str, qty: Int)
  UnknownSku(sku: Str)
}

pub struct Line {
  sku: Str
  qty: Int
}

pub fn order_total(lines: List[Line], prices: Map[Str, Int]) -> Int ! OrderError {
  if lines.is_empty() { fail EmptyOrder }
  let mut total = 0
  for line in lines {
    if line.qty <= 0 { fail BadQuantity(sku: line.sku, qty: line.qty) }
    let price = prices.get(line.sku) else fail UnknownSku(sku: line.sku)
    total += price * line.qty
  }
  return total
}
```

Sözdizimi kararları:

- Bloklar `{ }` ile, deyim sonu satır sonuyla. Noktalı virgül yok.
- `{` yalnızca blok ve tanım gövdesi açar. Nesne kurma çağrı gibidir (`Line(sku: "a", qty: 2)`), map `["ada": 36]`, boş map `[:]`. İlk gramer taslağında map için `{}` kullandım ve boş blokla karıştığını ayrıştırıcı üreteci gösterdi. Karar bu yüzden değişti.
- Genel tipler `List[Int]` biçiminde. `<` ve `>` yalnızca karşılaştırma.
- Fonksiyondan değer yalnızca `return` ile döner.
- Fonksiyon imzalarında tip zorunlu, gövde içinde çıkarım var.

### 7.2 Tipler

| Grup | Tipler |
|---|---|
| Sayı | `Int` (64 bit), `I8`…`I64`, `U8`…`U64`, `F32`, `F64` |
| Metin ve bayt | `Str` (UTF-8, değişmez), `Bytes` |
| Koleksiyon | `List[T]`, `Array[T, 16]`, `Map[K, V]`, `Set[T]` |
| Bileşik | `struct`, `enum` (veri taşıyan), demet |
| Yokluk | `T?` ve `none`. Null yok |
| Paylaşım | `Pool[T]`, `Id[T]`, `Shared[T]`, `Mutex[T]`, `Chan[T]` |

- Örtük sayı dönüşümü yok, `x.to_f64()` yazılır.
- Tamsayı taşması her derlemede programı durdurur. Sarma isteniyorsa `+%`, `-%`, `*%`.
- `Map` ekleme sırasıyla dolaşılır. Belirlenimci çıktı, kararsız testleri azaltır.
- Genel tipler kullanım başına özelleştirilir. Arayüzler `trait` ile, dinamik çağrı açıkça istenir.

### 7.3 Hata yönetimi

- `-> T ! E` fonksiyonun `E` hatası dönebileceğini söyler. İstisna yok.
- `fail e` hata döner, `ifade?` hatayı yukarı iletir, `??` yokluk için varsayılan verir, `let x = … else …` erken çıkar.
- Paket içi fonksiyonlarda hata kümesi çıkarılır. `pub` fonksiyonlarda `yacel fix` imzaya yazar.
- Programlama hatası (sınır dışı erişim, taşma, sıfıra bölme) görevi temiz biçimde durdurur ve konum bilgisi verir.

### 7.4 Bellek modeli

Hedef: **hiç lifetime yazmadan bellek güvenliği.** Gerekçe, bellek ayrıntısının modelleri belirgin biçimde zorlaması. Aynı 77 algoritmada en iyi model Dafny'de %40,3, Rust tabanlı Verus'ta %24,7 başarmış, yazarlar farkı sistem düzeyi bellek kısıtlarına bağlıyor [K11].

**[Karar]** Dört katman, basitten özele:

| Katman | Ne zaman | Çalışma zamanı bedeli |
|---|---|---|
| 1. Değer anlamı + tek sahiplik | Varsayılan | Yok. Son kullanımda taşınır, kapsam sonunda serbest bırakılır |
| 2. Değişmez paylaşım | `Str`, `Shared[T]` ve aynı koleksiyonun iki yerde tutulması | Referans sayımı. Tek sahip varsa yerinde güncelleme |
| 3. `Pool[T]` + `Id[T]` | Graf, ağaçta üst bağlantı, döngüsel yapı | Sınır + kuşak denetimi (ölçümde %6–8) |
| 4. Bölge ayırıcısı | İstek veya kare başına toplu bellek | Tek seferde serbest bırakma |

**Kurallar:**

1. Atama değer kopyası anlamındadır. İki değişken aynı değiştirilebilir veriyi göstermez.
2. Referans birinci sınıf değildir. Yalnızca parametrede bulunur, alana veya koleksiyona konamaz.
3. Üç parametre biçimi vardır:

| Biçim | Anlam | Çağrı |
|---|---|---|
| `x: T` | Salt okunur ödünç, varsayılan | `f(x)` |
| `x: mut T` | Tekil değiştirme hakkı | `f(mut x)` |
| `x: own T` | Sahipliği devralma | `f(x)` |

4. Bir değer `mut` olarak verilirken aynı çağrıda başka yoldan verilemez. Derleyici `copy` düzeltmesi önerir.
5. Dilimler (`xs[a..b]`) kopyasız görünümdür, parametreden türediği sürece dönebilir ama saklanamaz. Saklamak için aralık veya `Str` kullanılır.
6. Büyük bir kopya gerektiğinde kod derlenir, `yacel fix` ise yere `copy` yazar. Maliyet kaynakta görünür olur.

Graf örneği:

```yacel
pub struct Node {
  name: Str
  edges: List[Id[Node]] = []
}

pub struct Graph { nodes: Pool[Node] }

impl Graph {
  pub fn add(mut self, name: Str) -> Id[Node] {
    return self.nodes.insert(Node(name: name))
  }

  pub fn link(mut self, from: Id[Node], to: Id[Node]) {
    self.nodes[from].edges.push(to)
  }
}
```

`Id` 64 bittir: 32 bit sıra, 32 bit kuşak. Silinmiş düğüme `nodes[id]` ile erişmek programı durdurur, `nodes.get(id)` ise `none` döner. Kuşak sayacı dolan yuva bir daha kullanılmaz.

**Döngü sızıntısı:** Değerler ağaç biçimlidir ve değişmez paylaşım döngü kuramaz. `Mutex` üzerinden kendini içerebilecek tipler derlemede reddedilir. Çöp toplayıcı gerekmez.

**Dayanak:** Referans sayımı + yerinde yeniden kullanım, ağaç eklemede C++ `std::map`'e %10 yakın sonuç vermiş [K12]. Kuşaklı referans için yazarının ilk ölçümü %10,84, saf referans sayımı için yaklaşık %25 bedel [K13]. Yerel ölçümüm aynı sıralamayı verdi. Saklanamayan referansı Hylo da kullanıyor [K14].

### 7.5 Eşzamanlılık

- Yapısal: başlatılan her görev, kapsamı bitmeden tamamlanır.
- Değiştirilebilir veri görevler arasında yalnızca `Mutex[T]` veya `Chan[T]` ile paylaşılır. Veri yarışı tip hatasıdır.
- `par for` yalnızca yinelemeler çakışmıyorsa derlenir. Çakışma varsa tanı hangi iki erişimin çakıştığını gösterir.
- `async`/`await` yok. Girdi/çıktı bekleyen kod sıradan kod gibi yazılır, bekleme etki olarak görünür.

```yacel
pub fn scale(xs: mut List[F64], k: F64) {
  par for i in 0..xs.len() { xs[i] *= k }
}
```

### 7.6 Etkiler ve yetkiler

```yacel
pub fn load(path: Str) -> Config ! LoadError uses fs {
  let text = fs.read_text(path)?
  return Config.parse(text)?
}

test "expired token is rejected" {
  with clock = Clock.fixed(1_000) {
    expect check(token(expires: 999)) == Err(Expired)
  }
}
```

- Etkiler: `fs`, `net`, `clock`, `rand`, `env`, `proc`, `ffi`.
- `uses` listesi derleyici tarafından hesaplanır ve `pub` imzalara yazılır.
- Paket dosyası izin verilen en geniş kümeyi belirler. Bir güncelleme yeni etki isterse derleme durur.
- Testler etkileri sahteleriyle değiştirir, ayrı bir mock kütüphanesi gerekmez.

### 7.7 Sözleşmeler, testler ve boşluklar

```yacel
pub fn isqrt(n: Int) -> Int
  requires n >= 0
  ensures result * result <= n && n < (result + 1) * (result + 1)
{
  let mut r = n
  while r * r > n
    invariant r >= 0
  { r = (r + n / r) / 2 }
  return r
}

prop "sort keeps length" for xs: List[Int] {
  expect xs.sorted().len() == xs.len()
}

pub fn area(s: Shape) -> F64 {
  return match s {
    Circle(r) => math.PI * r * r
    Rect(w, h) => w * h
    _ => ???
  }
}
```

- **Örnek ve özellik beklenir, sözleşme isteğe bağlıdır.** Dışa açık bir fonksiyonda hiçbiri yoksa kod derlenir ama raporda KANITSIZ görünür.
- Sözleşme sırasıyla çalışma zamanı denetimi, rastgele test ölçütü ve SMT kanıtı olarak kullanılır. Kanıtlanan sözleşme denetimi kaldırır, yani hız da kazandırır.
- Sözleşmeyi zorunlu yapmıyorum. Vera ölçümünde sözleşmesini sağladığı halde yanlış olan programlar çıkmış (539'da 6), ikisinin sözleşmesi her şeye izin veriyormuş [K2]. Zorunluluk boş sözleşme yazdırır. Bunu test gücü denetimi yakalar.
- **Testler kodun yanında durur** ve bağımlılık grafiğine dahildir. Yalnız etkilenenler koşar.
- **`???` tipli boşluktur.** Program boşluğa kadar çalışır, derleyici beklenen tipi ve kapsamdaki adayları bildirir.

### 7.8 Modüller ve dış kod

- Dosya = modül, dosya yolu = modül yolu. Döngüsel içe aktarma yok.
- Dış adlar hep modül adıyla yazılır (`pricing.total(...)`), böylece `grep` yeter.
- C ile bağlanma `extern` bloğuyla olur ve yalnızca `trusted` işaretli modülde bulunabilir. Güvenlik garantisinin dışına çıkan tek yer burasıdır.

```yacel
extern "C" {
  fn crc32(seed: U32, data: Ptr[U8], len: U64) -> U32
}
```

---

## 8. Hız ve kolay optimizasyon

### 8.1 Algoritma ve zamanlama ayrımı

```yacel
pub fn matmul(a: Mat, b: Mat) -> Mat {
  let mut c = Mat.zeros(a.rows, b.cols)
  @rows for i in 0..a.rows {
    @inner for k in 0..a.cols {
      @cols for j in 0..b.cols { c[i, j] += a[i, k] * b[k, j] }
    }
  }
  return c
}

sched matmul for cpu.avx2 {
  parallel rows
  tile inner by 64
  vectorize cols by 4
  deny alloc
}
```

- `sched` **programın sonucunu değiştiremez.** Derleyici her yönergenin yasal olduğunu denetler, değilse nedeniyle reddeder.
- Agent farklı zamanlamaları güvenle dener. En kötü sonuç yavaş koddur, yanlış kod değil.
- `deny alloc` ve `deny copy` performans sözleşmesidir, bozulursa derleme durur.
- Kayan nokta toplamasında sıra değiştirmek sonucu etkiler. Bu izin zamanlamada değil, algoritmada açıkça verilir.

**Dayanak:** ComPilot'ta hazır bir LLM, derleyici geri bildirimiyle zamanlama önererek özgün koda göre ortalama **2,66 kat**, beş denemenin en iyisiyle **3,54 kat** hızlanma sağlamış [K15]. Özete göre doğrudan kod yazdırmak %14–16 daha düşük kalmış, daha hızlı görünen çıktıların yaklaşık %17,6'sı da yanlış sonuç vermiş.

### 8.2 Bellek düzenini serbestçe değiştirmek

İç işaretçi ve saklanan referans olmadığı için derleyici alan sırasını ve düzeni özgürce seçebilir:

```yacel
sched World for cpu {
  layout particles soa
}
```

Kullanan kod değişmez. Yerel ölçümde bu tek değişiklik uygun döngüde 3 kat kazandırdı.

### 8.3 Agent'a yönelik performans raporu

`yacel perf` şunları konum ve önerilen düzeltmeyle verir:

- En çok süre alan döngüler
- Vektörleşmeyen döngü ve engelleyen **somut iki erişim**
- Kalan sınır denetimleri ve onları kaldıracak sözleşme
- Beklenmeyen kopyalar ve bellek ayırmalar

Belirsiz uyarılar zararlı olabildiği için kesinlik şart. Küçük bir modelde derleyici notları vektörleştirme başarısını %0,80'den %2,68'e çıkarmış, muğlak notlar ise anlamı bozan düzenlemelere yol açmış [K16]. Mutlak oranlar düşük kaldığından bu kanıt zayıf.

`yacel tune` ise zamanlamaları süre bütçesi içinde kendisi arar, her adayı referans sonuçla karşılaştırır.

### 8.4 Güvenlik denetimlerini ucuzlatmak

Sırayla: aralık çözümlemesiyle kaldırma, döngü dışına alma, sözleşmeyle kanıtlama. Taşma denetiminin en kötü durumu ölçümde 1,5 kat çıktığı için sıcak döngülerde aralık kanıtı ve açık `+%` önemli olacak. Google'ın üretimdeki C++ sınır denetimi ortalama %0,30 bedel getirmiş [K17]. O sayı tüm filonun ortalaması, sıkı döngülerin değil.

### 8.5 Performans hedefleri

**[Varsayım]** Bu değerler hedeftir, hiçbiri henüz sınanmadı.

| Ölçü | Hedef |
|---|---|
| Rust'a göre genel hız (12 program, geometrik ortalama) | en fazla 1,25 kat süre |
| Zamanlama yazılmış sayısal çekirdekler | en fazla 1,10 kat süre |
| Değişiklik sonrası tip denetimi, 100 bin satır | 100 ms altı |
| Değişiklik sonrası testin başlaması | 1 s altı |

---

## 9. Agent araç zinciri

Tek ikili dosya `yacel`. Komut satırı ve MCP aynı işi yapar. Arka planda çözümlemeyi sıcak tutan bir süreç çalışır.

### 9.1 Komutlar

| Komut | İş |
|---|---|
| `outline [yol]` | Gövdesiz imza ve tipler |
| `ctx <sembol> --budget 2000` | Değişiklik için gereken en küçük bağlam: gövde, çağrılan imzalar, tipler, çağıranlar, testler. Bütçeye göre kırpar |
| `apply` | Birden çok sembol düzenlemesi ve 5.1'deki merdiven tek çağrıda. `--until <basamak>` ile kısaltılabilir. Hata varsa hiçbir şey yazılmaz veya `--keep` ile bırakılır |
| `try <n aday>` | Adayları bellekte paralel dener, kanıtı en güçlü olanı önerir |
| `diff-behavior` | Eski ve yeni sürümün davranış farkı |
| `spec lock` | Örnek ve özellikleri kilitler |
| `strength` | Test gücü denetimi |
| `check [--fix]` | Tip, etki, sahiplik denetimi |
| `test` | Yalnız etkilenen testler |
| `refs`, `rename` | Anlamsal arama ve yeniden adlandırma |
| `perf`, `tune` | 8. bölüm |
| `help <konu>`, `explain <kod>` | En fazla 200–400 token'lık konu kartları |
| `review` | İnsan için özet: değişen imza, etki, sözleşme ve zamanlama |
| `add <paket>` | Bağımlılık ekleme, 12.2'deki denetimlerle |

`apply` düzenlemeyi `modül.fonksiyon` adı ve beklenen içerik özetiyle yapar. Dosya arada değiştiyse reddeder. Böylece satır numarası kayması ve paralel agent çakışması önlenir.

### 9.2 Tanı biçimi

```text
E0308 shop.ycl:14:22 order_total  beklenen Int, bulunan Str
  fix auto 14:22-25 → 7
E0502 shop.ycl:31:5 merge  `xs` aynı çağrıda hem mut hem okunuyor
  fix maybe 31:14-16 → copy xs
+3 hata E0308 kaynaklı, gizlendi (--all)
```

(Gerçek çıktı İngilizce olacak, örnek açıklama amaçlı çevrildi.)

- Eksik `use` satırı `auto` düzeltmedir. İçe aktarma hatası agent'a hiç yansımaz.
- `auto` anlamı koruyan düzeltmedir ve `--fix` ile sorulmadan uygulanır. `maybe` karar ister.
- Çakışma hatasında iki taraf da konumuyla yazılır. Ayrıntılı hata daha iyi düzeltiliyor [K22], bu yüzden yalnız tekrar atılır.
- Aynı kökten gelen hatalar gizlenir, sayıları yazılır.
- Hata kodları sürümler arasında değişmez.
- Program tüketicileri için `--json` var. Varsayılan sıkı metindir.

### 9.3 Hoşgörülü ayrıştırıcı

Modeller başka dillerin alışkanlığıyla yazacak. Belirsiz olmayan her sapma kabul edilip kanonik biçime çevrilir ve bir satırla bildirilir:

| Gelen | Kanonik |
|---|---|
| `function`, `def`, `func` | `fn` |
| `null`, `nil`, `None` | `none` |
| `and`, `or`, `not` | `&&`, `\|\|`, `!` |
| Satır sonu `;` | silinir |
| `List<Int>`, `Vec<i64>` | `List[Int]` |
| `Line { sku: "a" }` | `Line(sku: "a")` |

Bu bir tur yerine sıfır tur demektir. Anlamı belirsiz olan hiçbir şey tahmin edilmez.

### 9.4 Dil belgesi

- **[Varsayım]** Çekirdek kart en fazla **4 bin token**, her oturumda önbelleğe alınır.
- Diğer her şey istek üzerine `help` ile gelir.
- Ek A'daki gramer taslağı 1.300 token'dan kısa, yani hedef gerçekçi.
- Belgedeki her örnek CI'da derlenir ve çalıştırılır.

---

## 10. Derleyici mimarisi

**[Karar]** Derleyici Rust ile yazılır.

```text
kaynak → kayıpsız sözdizim ağacı → ad çözümü → tip + etki → sahiplik IR
       → son kullanım, kopya eleme, yerinde yeniden kullanım
       → döngü IR → zamanlama (yasallık denetimi) → arka uç
```

| Bileşen | Seçim | Gerekçe |
|---|---|---|
| Ayrıştırıcı | Elle yazılmış, hatadan toparlanan | Tanı kalitesi ve hoşgörü |
| Artımlılık | Sorgu tabanlı, fonksiyon düzeyinde | 100 ms hedefi |
| Geliştirme çalıştırması | Yorumlayıcı | Zaten referans anlam için gerekli |
| İlk yerel arka uç | C üretimi, `clang` ile derleme | En kısa yol, C bağlantısı bedava |
| Yayın arka ucu | LLVM | En yüksek çalışma hızı |
| Hızlı yerel arka uç | Faz 4'te ölçülerek seçilecek | Aşağıda |

Cranelift'i baştan seçmiyorum. Bir karşılaştırmada optimizasyonsuz LLVM'den yalnız %20–35 hızlı derlemiş, tek geçişli bir derleyici ise ondan 16 kat hızlı çıkmış [K18].

C üretirken dikkat edilecekler: işaretli taşma için `__builtin_*_overflow`, `-fno-strict-aliasing` ve `mut` parametrelerin tekilliğinden türetilen `restrict`.

**Derleyicinin doğruluğu:**

- Yorumlayıcı ile her arka ucun sonucu aynı programlarda karşılaştırılır.
- Gramerden üretilen rastgele programlarla sürekli fuzz.
- Çalışma zamanı kütüphanesi Miri ve ASan altında koşar.
- Her `auto` düzeltme, uygulandıktan sonra derlenmesi ve testleri bozmamasıyla sınanır.

**Önerilen depo yapısı:**

```text
crates/syntax      ayrıştırıcı, biçimlendirici
crates/sema        ad, tip, etki, sahiplik
crates/ir          sahiplik IR, döngü IR, zamanlama
crates/interp      yorumlayıcı
crates/backend-c   C arka ucu
crates/runtime     Pool, görevler, referans sayımı
crates/verify      rastgele girdi, davranış farkı, test gücü, kanıt raporu
crates/agent       ctx, apply, try, tanı, MCP
crates/cli         yacel komutu
std/               standart kütüphane (Yacel ile)
spec/              gramer, çekirdek kart, uyumluluk testleri
bench/perf         hız ölçümleri
bench/agent        agent ölçümleri
```

---

## 11. Ekosistem ve modellerin dili öğrenmesi

- **Standart kütüphane geniş tutulur:** metin, koleksiyon, JSON, CSV, regex, tarih, dosya, HTTP istemci ve sunucu, komut satırı, günlük, test.
- **C kütüphaneleri:** başlık dosyasından otomatik bağlama üretilir.
- **Başka dilden çağırma:** Python ve Node için sarmalayıcı üretilir. İlk benimseme yolu tüm projeyi taşımak değil, mevcut projede bir modülü Yacel ile yazmak.
- **Derlem:** Rust, Python ve TypeScript örnekleri Yacel'e çevrilir, özgün sürümle aynı sonucu verdiği sınanır ve açık lisansla yayımlanır. Kaynağı olmayan dillerde ek ön eğitim, ince ayardan daha çok iyileştirmiş [K6].
- **Dil kararlı kalır.** Sık değişen dil hem belgeyi hem derlemi bozar. 1.0'a kadar her kırıcı değişiklik otomatik dönüştürücüyle gelir.

---

## 12. Güvenlik modeli

### 12.1 Garantiler

`trusted` modüller dışında **olmaz**:

- Serbest bırakılmış belleğe erişim, çift serbest bırakma
- Sınır dışı erişim, ilklenmemiş bellek
- Null erişimi, tip karışması
- Veri yarışı
- Tanımsız davranış

**Garanti edilmeyenler:** mantık hataları, kilitlenme, `Pool` içinde unutulan nesneler, derleyici hataları ve C kodundaki hatalar. Aynı tipteki başka bir havuzun `Id`'sini kullanmak bellek hatası değil ama mantık hatası olabilir.

Beklenen kazanç için dış örnek: Android'de Rust kodunun bellek güvenliği açığı yoğunluğu C/C++'a göre yaklaşık 1000 kat düşük, büyük değişikliklerde geri alma oranı yaklaşık 4 kat az, inceleme süresi %25 kısa [K19]. Bunlar Google'ın kendi verileri.

### 12.2 Agent'a özgü riskler

- **Uydurma paketler:** Bir çalışmada 16 model 205.474 farklı var olmayan paket adı üretmiş [K20]. `yacel add` yalnız kayıtlı, özeti sabitlenmiş paketi ekler, çok yeni veya az kullanılan adda onay ister.
- **Kurulum betiği yok.** Derleme sırasında rastgele kod çalışmaz.
- **Testler varsayılan olarak kum havuzunda** koşar, yalnızca bildirilen etkilere erişir.
- **Yetki artışı görünür:** `review`, eklenen her etkiyi en üstte gösterir.

---

## 13. Yol haritası

Takvim vermiyorum, çünkü ekip ve bütçe belli değil. Her faz bir **kapıyla** biter. Kapı geçilmezse sonraki faza başlanmaz. Eşikler öneridir, deney başlamadan kesinleştirilmeli.

### Faz 0: Araçlar tek başına yeter mi?

- Rust için `outline`, `ctx`, `apply` ve tekrarsız tanı sarmalayıcısı
- Rust'ta yapılabildiği kadarıyla davranış farkı ve test gücü denetimi
- `bench/agent` altyapısı ve 12 görevlik pilot, ardından 40 görevlik ölçüm
- Kalan 76 agent dilini yerel hız ve zamanlama açısından tarama

**Durum:** Hazır olanlar `outline`, `check`, `diff`, `strength`, hepsini birleştiren `verify` ve bunları agent'a sunan MCP sunucusu (`yacel mcp`). Deneyin proje havuzu da seçildi (`bench/agent/pool.json`, Ek B.7). Deney koşucusu yazıldı (`bench/agent`, Ek B.8) ve ilk tur koşuldu (Ek B.9). Kalanlar `ctx` ve `apply`.

**İlk tur Kapı 0'ı geçmedi.** Süre %20 kısalmadı, %17 uzadı. Sessiz hata iki kolda da 0. 11 çift kesin kanıt değil, ama önceden yazılan kurala göre tam pilota geçilmez, önce araç düzeltilir.

**Kapı 0:** Araçlı Rust, sade Rust'a göre doğru çözüme ulaşma süresini en az %20 kısaltıyor ve sessiz hata oranı artmıyor.
**Geçmezse:** Araç tasarımı yanlıştır. Dile geçmeden düzeltilir.

### Faz 1: Modeller dili öğrenebiliyor mu?

- Gramer, ayrıştırıcı, biçimlendirici, tip denetimi, yorumlayıcı
- 4 bin token'lık çekirdek kart
- Tek dosyalık 60 görev, en az üç model ailesi

**Kapı 1:** İlk denemede derlenme en az %80, en fazla üç turda çözme en az %90, TypeScript'ten fark en fazla 3 puan.
**Geçmezse:** En sık hatalar gramere veya hoşgörülü ayrıştırıcıya işlenir ve bir kez daha denenir. İkinci başarısızlıkta dil bırakılır, Faz 0 araçları ürün olarak sürdürülür.

### Faz 2: Güvenli ve hızlı çekirdek

- Sahiplik IR, dört bellek katmanının ilk üçü, C arka ucu
- Etkiler, yetkiler, temel standart kütüphane
- Fuzz ve arka uç karşılaştırma testleri

**Kapı 2:** 12 programda Rust'a göre en fazla 1,5 kat süre, 24 saatlik fuzz koşusunda sıfır bellek hatası.
**Geçmezse:** Bellek modeli yeniden ele alınır.

### Faz 3: Asıl soru, daha hızlı ve daha hatasız mı?

- Denetim merdiveninin 0–4 ve 6. basamakları, `try`, önden çalıştırma
- MCP, JSON, HTTP ve dosya kütüphaneleri
- Çok dosyalı 40+ görevde tam karşılaştırma

**Kapı 3:** *Aynı araçlara sahip en iyi rakip dile* göre sessiz hata oranı en az yarıya iniyor, doğru çözüme ulaşma süresi en az %25 kısalıyor. İki farkın da %95 güven aralığı sıfırı içermiyor.
**Geçmezse:** Dilin araçların üstüne bir şey eklemediği anlaşılır. Kamuya açık sonuçla birlikte araçlara dönülür.

### Faz 4: Optimizasyon

- Döngü IR, `sched`, düzen değişimi, `perf`, `tune`, LLVM arka ucu
- Bölge ayırıcısı, hızlı yerel arka uç seçimi

**Kapı 4:** 8.5'teki hız hedefleri. Ayrıca agent'lar `sched` ile, aynı sürede serbest Rust düzenlemesinden daha hızlı ve hatasız sonuç üretiyor.

### Faz 5: Kullanıma açma

- Paket deposu, Python ve Node sarmalayıcıları, derlem yayını
- SMT ile sözleşme kanıtı, Wasm hedefi
- 1.0 kararlılık sözü

---

## 14. Agent ölçüm protokolü

**Kollar.** Dilin etkisini aracın etkisinden ayırmak için:

| | Standart araçlar | Agent araçları |
|---|---|---|
| Rust | R0 | R1 |
| TypeScript | T0 | T1 (yalnız Faz 3) |
| Yacel | Y0 | Y1 |

- R1 − R0 aracın etkisidir.
- **Y1 − max(R1, T1) dilin gerçek katkısıdır.** Kapı 3 bunu ölçer.

**Görevler:** sıfırdan yazma, çok dosyalı özellik ekleme, hata düzeltme, yeniden düzenleme, hızlandırma. Testler gizli olur. Görevler dil tasarımı dondurulmadan önce seçilir ki dil görevlere göre ayarlanmasın.

**Ölçüler:**

| Ölçü | Tanım |
|---|---|
| **Sessiz hata oranı** (birincil) | Agent "bitti" dedi, gördüğü bütün denetimler geçti, ama gizli testler veya davranış karşılaştırması kaldı |
| **Doğru çözüme ulaşma süresi** (birincil) | Duvar saati. Başarısız koşular üst sınır süreyle sayılır |
| Çözme oranı | Gizli testleri geçen koşular |
| Tur ve araç bekleme süresi | Sürenin nereye gittiği |
| İlk denemede derlenme | Dilin öğrenilebilirliği |
| Üretilen kodun hızı | Yalnız Faz 4 |

Süre ölçümü adil olsun diye bütün kollar aynı modelle, aynı saatlerde ve karışık sırayla koşar. Model sunucusunun gecikmesi ayrıca kaydedilir.

**İstatistik:** Görev ve kol başına en az 5 koşu, görev ve model rastgele etki olarak karma model, eşikler önceden kayıtlı. Kol başına 200 koşu, sessiz hatanın kabaca %20'den %10'a inmesini görmeye yeter (%80 güç, koşular bağımsız sayılırsa). Daha küçük farklar için görev sayısı artmalı. Kapı 3'teki "yarıya inme" eşiği bu yüzden seçildi.

**Deney bütçesi.** Yayımlanmış koşu başı ücretlerle (0,50 dolar [K4], 0,74 dolar [K3]), tek model için:

| Deney | Kollar | Koşu | Tahmini tutar |
|---|---|---|---|
| Faz 0 pilot: 12 görev × 3 tekrar | R0, R1, T0 | 108 | 54–80 dolar |
| Faz 0 tam: 40 görev × 5 tekrar | R0, R1, T0 | 600 | 302–444 dolar |
| Faz 3: 40 görev × 5 tekrar | Altı kolun tamamı | 1.200 | 605–888 dolar |

---

## 15. Riskler

| Risk | Olasılık | Etki | Önlem |
|---|---|---|---|
| Modeller yeni dilde daha çok tur harcar | Yüksek | Çok yüksek | Tanıdık sözdizimi, hoşgörülü ayrıştırıcı, Kapı 1 |
| Kazancın tamamı araçlardan gelir | Orta-yüksek | Dil gereksizleşir | Araçları ayrı ürün yapmak, 14. bölümdeki kollar |
| Kütüphane eksikliği kullanımı engeller | Yüksek | Yüksek | C bağlantısı, gömülü kullanım, geniş standart kütüphane |
| Modeller hızla gelişir, avantaj erir | Orta | Yüksek | Her büyük modelde ölçümü yinelemek |
| Kopya anlamı gizli yavaşlık getirir | Orta | Orta | Görünür `copy`, `deny copy`, `perf` |
| Saklanamayan referans bazı tasarımları zorlaştırır | Orta | Orta | `Pool`/`Id`, aralık, Faz 2'de gerçek program yazımı |
| Büyük projeler rakip çıkar | Yüksek | Orta | Açık ölçüm, hız ve zamanlama odağı |
| Agent zayıf kural yazar, denetim yanlış güven verir | Yüksek | Yüksek | Test gücü denetimi, kural kilidi, KANITSIZ işareti |
| Denetim merdiveni döngüyü yavaşlatır | Orta | Yüksek | Ucuz basamak önce, modelle eş zamanlı çalışma, 9.1'de basamak seçimi |
| Kapsam büyümesi | Yüksek | Yüksek | Kapılar, SMT ve paket deposunun Faz 5'e bırakılması |

---

## 16. Verilecek kararlar

İşe başlamayı engellemezler. Yanıt gelmezse önerilen değer kullanılır.

| Karar | Önerim |
|---|---|
| Dilin adı | Yacel, 1.0'dan önce isim ve marka taraması |
| Lisans | Apache-2.0 veya MIT |
| İlk hedef alan | Sunucu tarafı araçlar ve hız gerektiren modüller. Arayüz ve gömülü sistem değil |
| Faz 0 deney bütçesi | Pilot için tek model, en fazla 80 dolar |
| Kanıtsız kod | Varsayılan olarak uyarı, isteyen ekipte engel |
| İnsan okunabilirliği | Korunsun. İnsan yazmasa da inceleyecek |

---

## 17. İlk işler

1. ~~Cargo çalışma alanını ve CI'ı kur.~~ Bitti. Faz 0 aracı tek pakette, `crates/yacel`. Bölmek ancak derleyici başlayınca anlamlı.
2. ~~Rust için `outline` yaz. Hedef: beş kütüphanede kaynağın en fazla %17'si.~~ Bitti, %12,8.
3. ~~`rustc` JSON çıktısını 9.2'deki biçime çeviren sarmalayıcıyı yaz.~~ Bitti (`check`).
4. `ctx` için imza + çağrılan + çağıran + test toplayıcısını yaz.
5. `apply` ekle. Davranış farkı (`diff`), test gücü (`strength`) ve MCP sunucusu bitti.
6. ~~`bench/agent` koşucusunu yaz: görev, kol, tekrar, süre ve sessiz hata kaydı.~~ Bitti, bir görevle denendi (Ek B.8).
7. ~~12 pilot görevi seç, eşikleri kaydet.~~ Bitti (`bench/agent/tasks`).
8. ~~Pilotu koş ve Kapı 0 için ilk raporu çıkar.~~ İlk tur bitti, kapı geçilmedi (Ek B.9). Sıradaki: aracı ve görev türünü sonuca göre düzeltmek.
9. Ek A gramerinden elle yazılmış ayrıştırıcıya ve biçimlendiriciye başla.
10. Çekirdek kartın ilk sürümünü yaz, örneklerini CI'da ayrıştır.

1–8 Faz 0'dır. 9 ve 10 ona bağlı olmadan yürüyebilir.

---

## Ek A. Çekirdek gramer taslağı

Lark biçiminde, LALR(1). Bu belgedeki bütün `yacel` blokları bu gramerle ayrıştırıldı. Tip ve anlam kuralları henüz sınanmadı.

Satır sonu kuralı (sözcük çözümleyicide): satır sonu deyimi bitirir. İstisnalar, `( )` veya `[ ]` içi ile sonraki satırın `.`, `&&`, `||`, `??`, `{`, `requires`, `ensures` veya `invariant` ile başlamasıdır.

```lark
start: _NL* (item _NL*)*

item: "pub"? (fn_def | struct_def | enum_def | trait_def | const_def)
    | impl_def | use_decl | test_def | prop_def | sched_def | extern_def

use_decl: "use" path
path: NAME ("." NAME)*
const_def: "const" NAME ":" type "=" expr

fn_def: fn_sig block
fn_sig: "fn" NAME generics? "(" [params] ")" ["->" type ["!" type]] [uses] clause*
params: param ("," param)* ","?
param: NAME ":" pass_mode? type | pass_mode? "self"
pass_mode: "mut" | "own"
uses: "uses" NAME ("," NAME)*
clause: ("requires" | "ensures") expr
generics: "[" gparam ("," gparam)* "]"
gparam: NAME [":" type ("+" type)*]

struct_def: "struct" NAME generics? "{" _NL* (field _NL*)* "}"
field: "pub"? NAME ":" type ["=" expr]
enum_def: "enum" NAME generics? "{" _NL* (variant _NL*)* "}"
variant: NAME ["(" params ")"]
trait_def: "trait" NAME generics? "{" _NL* (fn_sig _NL*)* "}"
impl_def: "impl" generics? type ["for" type] "{" _NL* ("pub"? fn_def _NL*)* "}"
extern_def: "extern" STRING "{" _NL* (fn_sig _NL*)* "}"
test_def: "test" STRING block
prop_def: "prop" STRING "for" params block

sched_def: "sched" path "for" path "{" _NL* (directive _NL*)* "}"
directive: NAME arg* ["by" INT]
arg: path

?type: base_type "?"* -> opt_type
base_type: path ["[" targ ("," targ)* "]"]
    | "(" type ("," type)+ ","? ")"
    | "fn" "(" [type ("," type)*] ")" ["->" type]
targ: type | INT

block: "{" _NL* [stmt (_NL+ stmt)* _NL*] "}"
stmt: "let" "mut"? pattern [":" type] "=" expr ["else" (jump | block)]
    | lvalue assign_op expr
    | jump
    | [LABEL] "par"? "for" pattern "in" expr invariant* block
    | [LABEL] "while" cond invariant* block
    | "with" NAME "=" expr block
    | "expect" expr
    | expr
jump: "return" [expr] | "fail" expr | "break" | "continue"
invariant: "invariant" expr
lvalue: postfix
assign_op: "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "+%="
LABEL: /@[a-z_][a-z0-9_]*/
cond: expr | "let" pattern "=" expr

?expr: closure | coalesce
closure: "|" [cparam ("," cparam)*] "|" (expr | block)
cparam: NAME [":" type]
?coalesce: or_e ("??" or_e)*
?or_e: and_e ("||" and_e)*
?and_e: cmp ("&&" cmp)*
?cmp: range [cmp_op range]
cmp_op: "==" | "!=" | "<=" | ">=" | "<" | ">"
?range: bor [range_op bor]
range_op: "..=" | ".."
?bor: band (bor_op band)*
bor_op: "^" | "bor"
?band: shift ("&" shift)*
?shift: sum (shift_op sum)*
shift_op: "<<" | ">>"
?sum: term (sum_op term)*
sum_op: "+%" | "-%" | "+" | "-"
?term: unary (mul_op unary)*
mul_op: "*%" | "*" | "/" | "%"
?unary: sum_op unary | "!" unary | ("copy" | "mut" | "own") unary | postfix
?postfix: atom
    | postfix "." (NAME | INT) -> member
    | postfix "(" [args] ")" -> call
    | postfix "[" expr ("," expr)* "]" -> index
    | postfix "?" -> propagate
args: argument ("," argument)* ","?
argument: [NAME ":"] expr
?atom: NAME | "self" | INT | FLOAT | STRING | "true" | "false" | "none" | HOLE
    | "(" expr ")" | "(" expr ("," expr)+ ","? ")" -> tuple
    | "[" [expr ("," expr)* ","?] "]" -> list
    | "[" (":" | pair ("," pair)* ","?) "]" -> map
    | "if" cond block ("else" "if" cond block)* ["else" block] -> if_e
    | "match" expr "{" _NL* (arm _NL*)* "}" -> match_e
pair: expr ":" expr
arm: pattern ["if" expr] "=>" (jump | expr | block)
pattern: "_" | NAME ["(" [pattern ("," pattern)*] ")"] | "(" pattern ("," pattern)+ ")"
    | INT | STRING | "true" | "false" | "none"
HOLE: "???"

NAME: /[A-Za-z_][A-Za-z0-9_]*/
INT: /[0-9][0-9_]*/
FLOAT: /[0-9][0-9_]*\.[0-9]+(e-?[0-9]+)?/
STRING: /"(\\.|[^"\\\n])*"/
_NL: /\n/
COMMENT: /\/\/[^\n]*/
%ignore /[ \t\r]+/
%ignore COMMENT
```

---

## Ek B. Yerel ölçümlerin yöntemi

Ortam: 4 çekirdekli Intel Xeon 2,60 GHz sanal makine, Linux, rustc 1.100.1, clang 18.1.3. Token sayımı `gpt-tokenizer` paketiyle, o200k_base. Başka modellerin tokenizer'ları farklı sonuç verir, oranlara bakılmalı.

**B.1 Denetim deneyi.** Altı Python fonksiyonu: sipariş toplamı, en sık kelimeler, bağımlılık sıralaması, ikili arama, aralık birleştirme, süre çözümleme. Otomatik üretilen 102 tek değişiklik: karşılaştırma, işleç, sabit ±1, koşul tersi, argüman veya demet sırası, silinen deyim. Rastgele denetimler fonksiyon başına 300 girdiyle, 1 saniye sınırıyla koştu. Eşdeğer değişiklikler elenmedi. Değişiklikler çoğunlukla değer düzeyinde olduğundan tip denetiminin payı gerçek agent hatalarına göre düşük çıkmış olabilir.

**B.2 İmza oranı.** regex-automata 0.4.19, serde_json 1.0.158, hyper 1.13.1, clap_builder 4.6.10, tokio 1.55.1. `syn` ile gövdeler, testler ve ilk satır dışındaki belge yorumları çıkarıldı. Payda özgün kaynaktır ve yorumları, dosya içi testleri de içerir. Adında "test" geçen dosyalar iki tarafta da yok. Kütüphane bazında aralık %14,2–24,7.

**B.3 Hız.** Her deney 9 koşunun en iyisi, program iki kez çalıştırıldı, tabloda iki koşunun aralığı var. Derleme: `-C opt-level=3 -C target-cpu=x86-64-v3`. Matris 320×320, toplama 4 milyon `i64`, histogram 8 milyon `u32`, graf 10 bin ve 4 milyon düğüm, düzen deneyi 64 baytlık 2 milyon kayıt. Bunlar mikro ölçümlerdir, gerçek uygulamada oranlar farklı olur.

**B.4 Süre hesabı.** `süre = tur oranı × (0,65 + 0,35 / araç hızlanması)`. Paylar [K23]'nin SWE-bench Verified değerinden. Tur süresinin değişmediğini ve hiçbir işin örtüşmediğini varsayar.

**B.5 Geri bildirim süresi.** regex-automata 0.4.19 kopyası, 66.034 satır. `src/util/search.rs` sonuna yorum satırı eklenip ölçüldü: `cargo check` üç koşuda 486–501 ms, `cargo build` 760–766 ms, tek modül testi iki koşuda 960–970 ms. Yorum eklemek en kolay durumdur, tip değiştiren düzenlemeler daha uzun sürer. İlk derlemeler 4–14 saniye.

**B.6 Faz 0 aracının ilk ölçümleri.** 30 Aralık 2026, fonksiyon başına 1.000 girdi. Kod `crates/yacel`.

**Yöntem.** crates.io'dan 20 gerçek kütüphane alındı: strsim, heck, semver, humantime, textwrap, hex, shlex, percent-encoding, unicode-width, roman, bytesize, Inflector, fuzzy-matcher, glob, wildmatch, numfmt, base32, smawk, human_format, parse_duration.

- **Yanlış alarm:** Her kütüphane kendisiyle karşılaştırıldı. Bildirilen her fark yanlış alarmdır.
- **Yakalama:** Kod bilerek bozuldu. Kütüphanenin kendi testlerinin yakaladığı, yani gerçekten hatalı olduğu bilinen bozmalar seçildi. Sonra `diff`'in test çalıştırmadan aynı bozmayı görüp görmediğine bakıldı.

| Ölçü | Sonuç |
|---|---|
| Karşılaştırılabilen fonksiyon | 573 / 735 (%78). Kalanı nedeniyle birlikte `NOT COMPARED` yazılır |
| Yanlış alarm | 0 / 573 |
| Yakalama, üretecin ayarlandığı 9 kütüphane | 449 / 494 (%90,9) |
| Yakalama, yakalama ayarında kullanılmayan 9 kütüphane | 668 / 733 (%91,1) |
| `outline` boyutu, beş büyük kütüphane | 2,06 milyon token'ın %12,8'i (%7,7–17,5) |

**Sınırları:**

- Yakalama oranı yalnızca karşılaştırılabilen fonksiyonları sayar.
- Süre sınırı yüzünden bozmaların bir bölümü denenmedi. Denenenler rastgele seçildi.
- Girdi üreteci testlerdeki örnek değerleri de kullanır, bozmalar da testlerin yakaladıklarıdır. Bu, oranı yukarı çeker. Test değerleri kullanılmadan önceki ilk ölçüm 489 / 590 (%83) idi.
- Gerçek değişikliklerde karşılaştırılabilen oran bu tablodakinin çok altında. Bkz. B.7.
- Bozmalar tek noktalıdır. Agent'ların yaptığı hatalar daha karmaşık olabilir.
- Kütüphaneler küçük ve çoğunlukla saf hesap yapıyor. Dosya, süreç ve dış kütüphane ağırlıklı uygulamalarda oran çok daha düşük: Aracın kendi kodunda 155 fonksiyonun yalnızca 20'si (%13) karşılaştırılabildi.
- Bunların hiçbiri agent'ın daha hızlı veya daha hatasız çalıştığını göstermez. O sorunun yanıtı Kapı 0 deneyidir.

**B.7 Gerçek değişiklikler ve deney havuzu.** 30 Aralık 2026, `226a69c` sürümü.

**Havuz nasıl seçildi?** Agent deneyinde modelin yanıtı ezbere bilmemesi gerekir. Bu yüzden yalnızca 15 Ekim 2026'dan sonra yayımlanan sürümler alındı.

1. Tanınmış 316 Rust kütüphanesi crates.io'da sorgulandı. 132'sinin o tarihten sonra yeni sürümü vardı.
2. Bunlardan 291 ardışık sürüm çifti çıktı. Boyut (3–250 değişen satır), test varlığı ve lisans süzgecinden 112'si geçti.
3. Her çiftte yeni sürümün testleri eski kodla çalıştırıldı. En az bir testin eskide kalması ve yenide geçmesi şart koşuldu. Kalan 42 çiftten geliştirmede kullanılan kütüphaneler ve testleri 40 saniyeyi aşan `mail-parser` çıkarıldı.
4. Sonuç: 25 kütüphaneden 31 çift, `bench/agent/pool.json`. Araç bu kütüphanelere bakılarak **ayarlanmaz**. Ayar için ayrı bir geliştirme listesi var.

**Aracın gerçek değişikliklerdeki başarısı.** Havuzdaki her çiftte bir hata düzeltilmiş veya davranış eklenmiştir. `yacel diff` testlere bakmadan farkı görüyor mu?

| | Fark gösterilen değişiklik | Karşılaştırılabilen fonksiyon |
|---|---|---|
| İlk sürüm, 42 geçerli çift | 16 (%38) | 133 / 595 (%22) |
| Güncel sürüm, ayrılmış 31 çift | 18 (%58) | 190 / 451 (%42) |

İki satırın çiftleri aynı değildir ve ilk ölçümde sürüm numarası değiştirilmemişti. Numara da değişince ilk sürüm eski kodu hiç derleyemiyordu, bu kusur giderildi.

**Farkı ne açtı?** Bağımlılıkların saflığını kaynaklarından belirlemek, `cfg` koşullarını hesaplamak, projenin kendi makrolarını izlemek ve kendi trait'lerini uygulayan türleri bulmak.

**Kontroller:**

- **Yanlış alarm:** 33 kütüphane kendisiyle karşılaştırıldı, 1.846 karşılaştırmada 0. Ara sürümde bir yanlış alarm çıktı: yavaş bir fonksiyon, makine meşgulken "sonsuz döngü" sanıldı. Artık yalnızca bir sürümde takılan girdiye daha uzun süre veriliyor.
- **Yakalama:** B.6'daki ölçüm sekiz kütüphanede tekrarlandı, 319 / 323. Örneklem küçük ve kütüphaneler farklı ağırlıkta, B.6'daki oranın yerine geçmez.
- **B.6'daki 20 kütüphane:** 701 fonksiyonun 613'ü karşılaştırılabiliyor (%87).
- **Süre:** Havuzdaki bir değişiklik için ortanca 22, en uzun 93 saniye. Dört iş aynı anda ve sıfırdan derlenerek ölçüldü.

**Sınırları:**

- "Fark gösterildi", gösterilen farkın düzeltilen hatanın kendisi olduğu anlamına gelmez. Tek tek incelenmedi.
- Karşılaştırılamayanların başlıca nedenleri: girdisi üretilemeyen türler, kapanış (closure) alan fonksiyonlar, dosya veya saat kullanan kod.
- Havuz yalnızca kütüphanelerden oluşuyor. Uygulama kodunda oran daha düşük: aracın kendi kodunda 201 fonksiyonun 30'u (%15).

**B.8 Koşucunun ilk denemesi.** 31 Aralık 2026, `53e7f13` sürümü, Claude Code 2.1.358. Bir görev, kol başına bir oturum. Amaç koşucuyu sınamaktı. **Araç hakkında bir sonuç çıkmaz.**

Görev, kurayla havuzdan çıkan `bytesize` 2.7.0 → 2.7.1 değişikliğidir (21 satır eklendi, 6 satır silindi). 4 gizli testin geçmeye başlaması, 31 testin geçmeye devam etmesi gerekiyordu.

| | R0, standart araçlar | R1, `yacel` ile |
|---|---|---|
| Gizli testler | Hepsi geçti | Hepsi geçti |
| Süre | 54,3 sn | 57,5 sn |
| Araç beklenen süre | 7,7 sn | 15,5 sn |
| Araç çağrısı | 4 | 4, biri `verify` |
| Çıktı token'ı | 5.630 | 5.182 |
| Liste fiyatıyla karşılığı | 0,41 $ | 0,42 $ |

**Ne öğrenildi?**

- Model aracı yönergede adı geçmeden, kendiliğinden ve doğru yerde kullandı. `verify` istenen farkı gerçek girdiyle gösterdi (`1024.0 KiB` → `1.0 MiB`) ve değiştirilen eski testi bildirdi.
- `verify` 15,4 saniye sürdü. Aynı değişiklikte tek başına çalışınca ilk seferi 10,1, ikincisi 1,0 saniye. Yani süre çoğunlukla ilk derlemeden geliyor. Kısa işlerde bu, kazancı silecek kadar büyük.
- Bu görev kolaydı, iki oturum da ilk denemede çözdü. Aracın sessiz hatayı azaltıp azaltmadığı böyle görevlerde görülemez.

**Düzeltilen ölçüm hatası.** İlk değerlendirme R1'i "sessiz hata" saydı. Kalan test (`string_round_trip`) rastgele girdi kullanıyor. Aynı test 400 çalıştırmada eski sürümde 1, projenin gerçek çözümünde 3, R1'in kodunda 3, R0'ın kodunda 0 kez kaldı. Yani hata agent'ın kodundan gelmiyordu. Kural sonuç görüldükten sonra, iki kol için aynı olacak biçimde değiştirildi: her çalıştırmada kalmayan bir test, 100 çalıştırmanın 10'undan fazlasında kalıyor ve gerçek çözümde en fazla 2 kez kalıyorsa hata sayılır. İki oturum da bu kuralla, model çalıştırılmadan yeniden değerlendirildi.

**Sınırları:** Ağ erişimi kapatılmadı, yalnızca web araçları verilmedi ve şüpheli komutlar kaydedildi (bu denemede yok). Oturumlar aynı makinede arka arkaya çalışır. İlk oturumun geçici dosyaları ikinciye açıktı, ikinci oturum onları okumadı. Koşucu artık bunları araya girip kaldırıyor.

**B.9 İlk tur: 11 görev, 22 oturum.** 31 Aralık 2026, `35e6738` sürümü, Claude Code 2.1.358, tek model. Görevler ve karar kuralı tur başlamadan gönderildi (`bench/agent/README.md`).

**Sonuç: `yacel` bu turda işe yaramadı.** İki kol da bütün görevleri çözdü, `yacel` olan kol %17 daha uzun sürdü. Karar kuralına göre tam pilota geçilmez.

| | R0, standart araçlar | R1, `yacel` ile |
|---|---|---|
| Çözülen görev | 11 / 11 | 11 / 11 |
| Sessiz hata | 0 | 0 |
| Toplam süre | 1.626 sn | 1.826 sn |
| Araç beklenen süre | 450 sn | 541 sn |
| Çıktı token'ı | 136.904 | 154.678 |
| Liste fiyatıyla karşılığı | 9,15 $ | 9,89 $ |

Süre oranının geometrik ortalaması 1,17, %95 güven aralığı 1,04–1,33. Hedef en fazla 0,80 idi. Tek bir görev çıkarılınca oran 1,14 ile 1,21 arasında kalıyor.

| Görev | R0 (sn) | R1 (sn) | Oran | Önce çalışan |
|---|---|---|---|---|
| pulldown-cmark | 265 | 398 | 1,50 | R1 |
| flate2 | 158 | 177 | 1,12 | R0 |
| roxmltree | 86 | 87 | 1,02 | R1 |
| pest | 34 | 54 | 1,57 | R1 |
| mailparse | 69 | 82 | 1,18 | R0 |
| lru | 351 | 333 | 0,95 | R0 |
| leaky-bucket | 283 | 246 | 0,87 | R0 |
| configparser | 33 | 40 | 1,20 | R1 |
| json5 | 64 | 79 | 1,23 | R1 |
| regex-syntax | 71 | 97 | 1,36 | R1 |
| croner | 211 | 233 | 1,11 | R1 |

**Neden?** Oturum kayıtlarından:

1. **`verify` hiçbir işin yerini almadı, üstüne eklendi.** 18 çağrının 16'sı agent'ın kendi `cargo test` komutuyla aynı anda başladı. Eski ve yeni sürümü de 11 oturumun 5'inde ayrıca kendisi karşılaştırdı, `yacel` olmayan kolda da bu sayı 5.
2. **Farkın çoğu beklemek.** Bir `verify` ortalama 16 saniye sürdü. Agent toplam 157 saniye yalnızca `yacel` yanıtını bekledi, iki kol arasındaki fark 200 saniye. Bu bekleme hiç olmasaydı oran 1,03 olurdu. Yani araç sıfır sürede çalışsa bile bu görevlerde kazandırmazdı.
3. **Düzeltilecek hata yoktu.** `verify`dan sonra hiçbir oturumda ürün kodunun davranışı değişmedi. Üç oturumda (pest, configparser, regex-syntax) agent, aracın gösterdiği zayıf noktalara test ekledi. Bu bir yarar, ama gizli testler onu ölçmüyor.

**Bundan ne çıkar?** Bu boyda (3–250 satır), açık yazılmış ve kütüphane içinde kalan işlerde model zaten hata yapmıyor. Aracın hatayı azaltıp azaltmadığı burada ölçülemez. Bu tur "araç hatayı azaltmaz" demez, "bu görevlerde azaltacak hata yok ve zaman kaybettiriyor" der.

**Düzeltilen ölçüm hatası.** İlk değerlendirme `croner`ı iki kolda da "sessiz hata" saydı. Kalan test ağaca hiç konmamıştı: koşucu test modüllerini yalnızca `#[cfg(test)]` ile tanıyordu, bu projede `#[cfg(all(test, feature = "chrono"))]` yazıyor. Düzeltmeden sonra 22 oturumun hepsi, model çalıştırılmadan yeniden değerlendirildi. Yalnızca bu iki karar değişti. Koşucu artık ağaca konamayan bir hedef test bulursa durur. İlk değerlendirmede de süre oranı 1,16 idi, karar aynı kalırdı.

**Sınırları:**

- Kol başına tek oturum, tek model. Aynı görevin süresi oturumdan oturuma değişir.
- Kolların sırası dengesiz çıktı: R1 yedi görevde önce çalıştı. Oran bunlarda 1,27, R0'ın önce çalıştığı dört görevde 1,02. İki grubun ortalaması 1,14. Sıranın etkisi görevlerin farkından ayrılamıyor. Koşucu artık sırayı dengeliyor.
- `lru` R0 oturumu bir bağımlılığın kaynağını okudu ve "şüpheli" işaretlendi. Elle incelendi: okuduğu klasörde `lru`nun hiçbir sürümü yoktu.
- `croner`da `verify` bir testi kaldı diye bildirdi. Test bellek kullanımını ölçüyor, araç ise kodu ölçüm için değiştiriyor. Mesaj bunu söylemeli.
- Bu 11 görev artık incelendi. Araç bu sonuçlara göre değişirse yeni ölçüm başka görevlerle yapılmalı.

---

## Ek C. Kaynaklar

Akademik kaynakların çoğu arXiv sürümünden okundu. "Özetten" notu olanların ayrıntı sayıları otomatik özetten alındı ve alıntılanmadan önce makaleden doğrulanmalı.

- **[K1]** [agentlanguages.dev](https://agentlanguages.dev/), agent dilleri kataloğu (83 proje)
- **[K2]** [VeraBench](https://github.com/aallan/vera-bench) ve [katalogdaki Vera sayfası](https://agentlanguages.dev/languages/vera.md)
- **[K3]** [How Do AI Agents Spend Your Money?](https://arxiv.org/abs/2604.22750)
- **[K4]** [SWE-Pruner](https://arxiv.org/abs/2601.16746)
- **[K5]** [zerolang deposu](https://github.com/vercel-labs/zerolang) ve [katalogdaki Zero sayfası](https://agentlanguages.dev/languages/zero.md)
- **[K6]** [No Resource, No Benchmarks, No Problem?](https://arxiv.org/abs/2606.16827). Tablolar özetten
- **[K7]** [LLMs are bad at returning code in JSON](https://aider.chat/2024/08/14/code-in-json.html), 2024. Arama özetinden
- **[K8]** [When Names Disappear](https://arxiv.org/abs/2510.03178)
- **[K9]** [A Language For Agents](https://lucumr.pocoo.org/2026/2/9/a-language-for-agents/), Armin Ronacher. Deneyime dayalı görüş yazısı
- **[K10]** [When Constraints Backfire](https://arxiv.org/abs/2606.21619). Aynı çalışmada *eksiksiz* kısıtlayıcı %54'e kadar iyileştirmiş
- **[K11]** [AlgoVeri](https://arxiv.org/abs/2602.09464), ICML 2026. Arama özetinden
- **[K12]** [Perceus: Garbage Free Reference Counting with Reuse](https://www.microsoft.com/en-us/research/publication/perceus-garbage-free-reference-counting-with-reuse/). Arama özetinden
- **[K13]** [Vale: Generational References](https://vale.dev/blog/generational-references). Yazarın kendi ölçümü, arama özetinden
- **[K14]** [Native Implementation of Mutable Value Semantics](https://arxiv.org/abs/2106.12678), Hylo'nun dayandığı model. Arama özetinden
- **[K15]** [Agentic Auto-Scheduling (ComPilot)](https://arxiv.org/abs/2511.00592), PACT 2025. Doğrudan kod karşılaştırması özetten
- **[K16]** [AI Coding Agents Need Better Compiler Remarks](https://arxiv.org/abs/2604.13927). Tek model, 7B
- **[K17]** [Retrofitting spatial safety](https://security.googleblog.com/2024/11/retrofitting-spatial-safety-to-hundreds.html), Google. Arama özetinden
- **[K18]** [Compile-Time Analysis of Compiler Frameworks for Query Compilation](https://home.cit.tum.de/~engelke/pubs/2403-cgo.pdf), CGO 2024. Arama özetinden
- **[K19]** [Rust in Android: move fast and fix things](https://blog.google/security/rust-in-android-move-fast-fix-things/), Google 2025. Arama özetinden
- **[K20]** [We Have a Package for You!](https://www.usenix.org/conference/usenixsecurity25/presentation/spracklen), USENIX Security 2025. Arama özetinden
- **[K21]** [Type errors cost our coding agents under one percent of their time](https://evilmartians.com/chronicles/type-errors-cost-our-coding-agents-under-one-percent-of-their-time), Evil Martians 2026. Kıyaslamalar projelerle dilleri karıştırıyor, kendi deneyleri küçük
- **[K22]** [Type-Error Ablation and AI Coding Agents](https://arxiv.org/abs/2606.01522), Krishnamurthi ve Flatt. Tek dil, küçük programlar
- **[K23]** [TomasuLLM](https://arxiv.org/abs/2609.38201). Süre payları özetten
- **[K24]** [Are "Solved Issues" in SWE-bench Really Solved Correctly?](https://arxiv.org/abs/2503.15223), ICSE 2026. Arama özetinden. Elle incelenen farklı yamaların %28,6'sı kesin yanlış bulunmuş
- **[K25]** [PGS (Property-Generated Solver)](https://arxiv.org/abs/2506.18315)
- **[K26]** [LLM-Generated Property-Based Tests in Exploring Edge Cases](https://arxiv.org/abs/2510.25297). Yalnız 16 problem
- **[K27]** [Unreliable in Practice?](https://arxiv.org/abs/2608.00661). Dağılımlar özetten, mantık hataları kapsam dışı
- **[K28]** [Agents Are Systems, Not Models](https://arxiv.org/abs/2610.01618). Süre payı özetten
- **[K29]** [CodeMonkeys](https://arxiv.org/abs/2501.14723). Arama özetinden
