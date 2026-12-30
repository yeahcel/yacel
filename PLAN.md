# AI agent'lar için programlama dili: araştırma ve uygulama planı

- **Çalışma adı:** Yacel (dosya uzantısı `.ycl`). Depo adından geldi, değiştirilebilir.
- **Tarih:** 30 Aralık 2026
- **Durum:** Plan. Derleyici henüz yok. Bu belgedeki dil örnekleri yalnızca sözdizimi açısından sınandı.

Metindeki iddiaların dayanağı şöyle işaretli:

| İşaret | Anlamı |
|---|---|
| [K1], [K2]… | Yayımlanmış kaynak, listesi Ek C'de |
| **[Ölçüm]** | Bu plan için yapılan yerel ölçüm, yöntemi Ek B'de |
| **[Model]** | Yayımlanmış verilere göre ayarlanmış hesap, deney sonucu değil (Ek B.4) |
| **[Karar]** | Kanıta dayanan ama benim yaptığım tasarım seçimi |
| **[Varsayım]** | Henüz sınanmamış, 13. bölümdeki kapılarda sınanacak |

---

## 1. Kısa cevap

**Mümkün mü?** Evet. Gereken parçaların hepsi ayrı ayrı kanıtlanmış durumda: lifetime yazmadan bellek güvenliği, C'ye yakın hız, algoritmadan ayrı optimizasyon ve makinenin okuyacağı derleyici tanıları. Agent'lar için dil tasarlamaya çalışan 83 proje de kayıtlı [K1].

**Zor olan ne?** Dili yazmak değil, dilin gerçekten daha az işle sonuç verdiğini kanıtlamak. İncelediğim projelerden yalnızca biri (Vera) agent başarı oranı yayımlamış, o ölçümde de TypeScript önde çıkmış [K2].

**En önemli üç bulgu:**

1. **Kodu kısaltmak neredeyse hiç kazandırmıyor.** Agent maliyetini kodun uzunluğu değil, tur sayısı ve okunan bağlam belirliyor. Yazılan kodu %30 kısaltmak toplam maliyeti yaklaşık %1 düşürür. Turları %30 azaltmak ise yaklaşık %40 düşürür **[Model]**.
2. **Yeni dilin bir öğrenme bedeli var.** Tur sayısı artarsa yeni dil zarar ettirir. Dil belgesi bağlama 6 bin token ekliyor ve turlar %30 artıyorsa maliyet yaklaşık %60 yükselir **[Model]**.
3. **Kazancın büyük kısmı araç zincirinden gelebilir.** Bu durumda önce mevcut diller üzerinde denemek gerekir. Araçlar tek başına yetiyorsa yeni dile gerek kalmayabilir.

**Önerim:** Dili bir seferde yazmaya başlama. Önce agent araç zincirini Rust üzerinde kur ve ölç. Paralelde küçük bir Yacel yorumlayıcısı yazıp modellerin dili belgeden öğrenebildiğini sına. İki sonuç da olumluysa derleyiciye geç. Her aşamanın bir durdurma ölçütü var (13. bölüm).

---

## 2. Agent maliyeti nereden geliyor?

### 2.1 Yayımlanmış veriler

| Bulgu | Değer | Kaynak |
|---|---|---|
| Kodlama görevi başına ortalama token | 2,00 milyon | [K3] |
| Girdinin toplam token içindeki payı (OpenHands) | %98,9 | [K3] |
| Önbellekten tekrar okunan bağlam | token'ların %95'i, maliyetin %52'si | [K3] |
| Yeni girdi (dosya, log, araç çıktısı) | token'ların %4'ü, maliyetin %26'sı | [K3] |
| Modelin ürettiği çıktı | token'ların %0,8'i, maliyetin %22'si | [K3] |
| Yarı sayıda LLM çağrısı yapan sade harness | %79 daha az token, benzer doğruluk | [K3] |
| Okuma işlemlerinin payı (Mini SWE Agent) | %76,1 | [K4] |
| Python yerine OCaml yazmanın bedeli | 1,28–1,69 kat çıktı token'ı | [K5] |
| Son çözüm dosyasının çıktı içindeki payı | %4,5–8,4 | [K5], özetten |

Yani agent bütçesinin çoğunu kod yazmaya değil, kodu bulmaya, okumaya ve hatadan dönmeye harcıyor.

### 2.2 Maliyet modeli

[K3]'teki dağılıma göre ayarladığım basit model (formül Ek B.4'te) şunu veriyor:

| Senaryo | Token | Maliyet |
|---|---|---|
| A. Yazılan kod %30 kısalır | ~%0 | **−%1** |
| B. A + okunan içerik %10 azalır | −%8 | −%7 |
| C. Sıkı araç çıktısı: yeni girdi %40 azalır | −%30 | −%26 |
| D. Tur sayısı %30 azalır | −%50 | −%41 |
| E. C ve D birlikte | −%65 | −%55 |
| F. Kötü yeni dil: +6 bin token belge, +%30 tur | +%82 | **+%60** |
| G. F, ama sıkı araç çıktısıyla | +%31 | +%20 |
| **H. Hedef: +6 bin token belge, −%25 tur, −%40 yeni girdi** | −%51 | **−%44** |

Başa baş noktası da belli:

- Araç desteği olmadan, dil yalnızca kendi belgesinin bedelini çıkarmak için turları **en az %8 azaltmalı**.
- Sıkı araç çıktısıyla, turlar **%13'e kadar artsa bile** zarar etmez.

Bunlar model sonucudur, deney sonucu değil. Gerçek değerler Faz 0 ve Faz 3'te ölçülecek.

### 2.3 Tasarım varsayımlarının yerel ölçümü

**Sözdizimi uzunluğu.** Aynı üç fonksiyon dört dilde yazıldı (o200k tokenizer):

| Yacel | Python | Rust | Go |
|---|---|---|---|
| 430 | 445 | 587 | 643 |

Yacel, tipleri ve hata türlerini açıkça yazdığı halde Python düzeyinde kalıyor. Örneklem küçük ve dört sürümü de ben yazdım.

**Gövdesiz okuma.** Beş gerçek Rust kütüphanesinde (2,06 milyon token) yalnızca imza ve tipler kaynağın **%16,6'sı**, yalnızca dışa açık olanlar **%11,7'si** çıktı. Agent'a önce imzaları gösteren bir araç, okuma yükünü büyük ölçüde azaltabilir.

**Tanı biçimi.** Beş tipik hatalı aynı Rust dosyası:

| Biçim | Token |
|---|---|
| `rustc` ham JSON | 6.037 |
| `rustc` insan biçimi | 765 |
| Düzeltme içeren sade JSON | 278 |
| **Düzeltme içeren sıkı metin** | **148** |

"Agent için JSON" sloganı bu yüzden yanıltıcı. Gereken şey *yapı*, JSON değil.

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

Son satır en öğreticisi. **Doğru bellek düzeni 3 kat kazandırırken güvenlik denetimleri çoğu yerde %5–30 kaybettiriyor.** Dil, düzeni kolayca değiştirmeye izin verirse güvenliğin bedelini fazlasıyla geri alabilir.

---

## 3. Mevcut girişimler

| Proje | Yaklaşım | Hedef | Agent başarı kanıtı |
|---|---|---|---|
| Vera [K2] | Zorunlu sözleşme, SMT kanıtı, değişken adı yok | WebAssembly | 60 problem: Vera %98,7, Python %96,7, TypeScript %99,7. Kendi ölçümleri, model başına tek koşu |
| Zero (zerolang) [K6] | JSON tanı, açık yetenekler, yerel ikili | Yerel, Wasm | Bulamadım. Projenin kimliği de değişiyor: Mayıs 2026'da sistem dili olarak tanıtıldı, okuduğum README ise "dil değil, makine kodu araç seti" diyor |
| MoonBit [K1] | Semantik örnekleyici, olgun araç zinciri | Wasm, JS, yerel | Katalogda sayı yok |
| NanoLang [K1] | Her fonksiyona zorunlu test | C, Wasm, LLVM | Yok |
| Magpie [K1] | SSA'yı doğrudan yüzey dili yapmak | LLVM | Yok. Kendi beyanı: işlem başına ~2,3 kat token |
| Codong [K1] | Her işin tek yolu | Go üzerinden yerel | Yalnız token sayısı, tek görev |
| Edict [K1] | Sözdizimi yok, doğrudan JSON AST | Wasm | Yok |

Bundan üç sonuç çıkıyor:

- **Alan kalabalık.** "Agent için dil" fikri tek başına ayırt edici değil.
- **Boş görünen yer:** yerel hız, algoritmadan ayrı optimizasyon ve *toplam agent maliyetini* bağımsız ölçen bir karşılaştırma. Yukarıdaki yedi projede üçünü birlikte görmedim. Kalan 76'sını incelemedim, bu Faz 0'da doğrulanacak.
- **Olumlu işaret:** Vera'nın eğitim verisi yok. Buna rağmen güncel modeller dili yalnızca belgesinden kullanıp %98,7'ye ulaşıyor. Bu ölçüm küçük ve doygun, ama öğrenmenin imkânsız olmadığını gösteriyor.

Karşı kanıt da var. Daha eski modeller, hiç kaynağı olmayan dillerde (Gleam, MoonBit) zor fonksiyonlarda **%0–1** başarıda kalmış, örnek ve belge eklemek sınırlı iyileştirmiş [K7]. O deneyde derleyici geri bildirimi yoktu. Öğrenilebilirlik bu yüzden en büyük risk ve ilk sınanacak şey.

---

## 4. Stratejik seçenekler

| Seçenek | Artısı | Eksisi |
|---|---|---|
| A. Yalnız araç zinciri (Rust, Go, TS üzerinde) | Öğrenme bedeli yok, hemen kullanılır | Dilin anlamı değişmediği için çözümlemeler sınırlı kalır |
| B. Mevcut dilin lehçesi | Ekosistem kısmen gelir | Ana dilin karmaşıklığı da gelir, üst akıma bağımlılık |
| C. Sıfırdan dil | Anlam araçlara göre seçilir | Ekosistem ve eğitim verisi yok |

**[Karar] Önce A, sonra C.** A tek başına değerli bir ürün olur ve C'nin karşılaştırma tabanını oluşturur. Araçların çekirdeği iki yolda da kullanılır. B'yi önermiyorum, çünkü iki tarafın da zayıflığını alıyor.

---

## 5. Daha kısa çalışmayla daha çok iş: kaldıraçlar

Beklenen etkiye göre sıralı:

| # | Kaldıraç | Neyi azaltır | Yacel'deki karşılığı | Bugün mevcut dillerde yapılabilir mi? |
|---|---|---|---|---|
| 1 | Hataları tur harcamadan düzeltmek | Tur | `check --fix`, hoşgörülü ayrıştırıcı | Kısmen (`cargo fix`, `eslint --fix`) |
| 2 | Birden çok düzenleme + denetim + testi tek çağrıda yapmak | Tur | `yacel apply` | Evet |
| 3 | Yalnız gereken bağlamı vermek | Okuma | `yacel ctx <sembol> --budget N` | Evet, imza çıkarıcıyla |
| 4 | Kısa ve kök nedene odaklı çıktı | Okuma | Sıkı tanı, tekrar eden hataları gizleme | Evet, sarmalayıcıyla |
| 5 | Yalnız etkilenen testleri koşmak | Süre, log | `yacel test` | Evet, bazı araçlarla |
| 6 | Hatayı derlemede yakalamak | Tur | Tip, etki, sahiplik, null yokluğu | Dile bağlı |
| 7 | İmzanın her şeyi söylemesi | Okuma | Hata türü, etki ve erişim biçimi imzada | Kısmen |
| 8 | Yarım programı çalıştırabilmek | Tur | Tipli boşluk `???` | Kısmen (`todo!()`) |
| 9 | Belirlenimci testler | Boşa tur | Saat ve rastgelelik etki olarak takılır | Disiplinle |
| 10 | Zengin standart kütüphane | Okuma, bağımlılık | JSON, HTTP, regex, CSV yerleşik | Dile bağlı |
| 11 | Optimizasyonu koddan ayırmak | Hatalı düzenleme | `sched` bloğu | Sınırlı |
| 12 | Kısa sözdizimi | Çok az | Yan etki, hedef değil | — |

Bu sıralamayı destekleyen kanıtlar:

- Derleyiciye erişim, agent'ların taban çizgisini geçtiği C görevlerinde sözdizimi hatalarını %75, tanımsız başvuruları %87 azaltmış [K8].
- TypeScript'te derleme hatalarının %94'ü tip hatası, yalnız %6'sı sözdizimi [K9]. Asıl kazanç gramerde değil, tip bilgisinde.
- Modele doldurulacak yerin tip tanımlarını vermek belirgin yarar sağlıyor [K10].

---

## 6. Tasarım ilkeleri

1. **Tanıdık yüzey, yeni anlam.** Sözdizimi Rust, TypeScript ve Go bilen bir modelin tahmin edeceği gibi olmalı. Yenilik anlam ve araçlarda olsun.
2. **Agent niyeti yazar, derleyici olguyu yazar.** Etkiler, hata kümeleri ve kopyalar derleyici tarafından hesaplanıp kaynağa işlenir. Agent bunları üretmek için token harcamaz ama okurken görür.
3. **Yerel akıl yürütme.** Bir fonksiyonu anlamak için imzasını ve gövdesini okumak yeter.
4. **Tek yazılış.** Biçimlendirici derleyicinin parçasıdır. Aynı programın tek bir kanonik metni olur.
5. **Her hata uygulanabilir olsun.** Kod, yer, neden ve mümkünse hazır düzeltme.
6. **Her çıktının token bütçesi olsun.**
7. **Geliştirme ve yayın derlemesi aynı davransın.** Yalnız hız değişir.
8. **Doğruluk ile hız ayrı yerde dursun.** Optimizasyon sonucu değiştiremesin.
9. **Metin asıl kaynaktır.** `git`, `grep` ve insan incelemesi çalışmaya devam eder.

Bilerek **yapılmayacaklar**:

| Yapılmayacak | Neden |
|---|---|
| JSON veya AST'yi kaynak biçimi yapmak | Token'ı artırır. 2024 modelleri JSON içinde daha kötü kod yazmış [K11]. Yeni modellerde etki küçülmüş olabilir |
| Değişken adlarını kaldırmak | Adlar karıştırılınca çıktı tahmini 9,6–14,2 puan düşmüş [K12] |
| Girintiyi anlamlı yapmak | Agent'ların parça düzenlemesini zorlaştırıyor [K13] |
| Makro, aşırı yükleme, örtük dönüşüm, kalıtım | Yerel akıl yürütmeyi bozuyor |
| İçe aktarma takma adı, joker, yeniden dışa aktarma | `grep` ile bulunabilirliği bozuyor [K13] |
| Kısıtlı üretime (constrained decoding) bağımlı olmak | Eksik bir kısıtlayıcı doğruluğu %81'e kadar düşürebiliyor [K14]. Ayrıca her API özel gramer sunmuyor |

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

Hedef: **hiç lifetime yazmadan bellek güvenliği.** Gerekçe, bellek ayrıntısının modelleri belirgin biçimde zorlaması. Aynı 77 algoritmada en iyi model Dafny'de %40,3, Rust tabanlı Verus'ta %24,7 başarmış, yazarlar farkı sistem düzeyi bellek kısıtlarına bağlıyor [K15].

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

**Dayanak:** Referans sayımı + yerinde yeniden kullanım, ağaç eklemede C++ `std::map`'e %10 yakın sonuç vermiş [K16]. Kuşaklı referans için yazarının ilk ölçümü %10,84, saf referans sayımı için yaklaşık %25 bedel [K17]. Yerel ölçümüm aynı sıralamayı verdi. Saklanamayan referansı Hylo da kullanıyor [K18].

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

- **Sözleşme isteğe bağlıdır.** Sırasıyla çalışma zamanı denetimi, otomatik özellik testi ve SMT kanıtı olarak kullanılır. Kanıtlanan sözleşme denetimi kaldırır, yani hız da kazandırır.
- Zorunlu yapmıyorum. Vera ölçümünde sözleşmesini sağladığı halde yanlış olan programlar çıkmış (539'da 6) [K2]. Zayıf sözleşme yanlış güven verir.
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

**Dayanak:** ComPilot'ta hazır bir LLM, derleyici geri bildirimiyle zamanlama önererek özgün koda göre ortalama **2,66 kat**, beş denemenin en iyisiyle **3,54 kat** hızlanma sağlamış [K19]. Özete göre doğrudan kod yazdırmak %14–16 daha düşük kalmış, daha hızlı görünen çıktıların yaklaşık %17,6'sı da yanlış sonuç vermiş.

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

Belirsiz uyarılar zararlı olabildiği için kesinlik şart. Küçük bir modelde derleyici notları vektörleştirme başarısını %0,80'den %2,68'e çıkarmış, muğlak notlar ise anlamı bozan düzenlemelere yol açmış [K20]. Mutlak oranlar düşük kaldığından bu kanıt zayıf.

`yacel tune` ise zamanlamaları süre bütçesi içinde kendisi arar, her adayı referans sonuçla karşılaştırır.

### 8.4 Güvenlik denetimlerini ucuzlatmak

Sırayla: aralık çözümlemesiyle kaldırma, döngü dışına alma, sözleşmeyle kanıtlama. Taşma denetiminin en kötü durumu ölçümde 1,5 kat çıktığı için sıcak döngülerde aralık kanıtı ve açık `+%` önemli olacak. Google'ın üretimdeki C++ sınır denetimi ortalama %0,30 bedel getirmiş [K21]. O sayı tüm filonun ortalaması, sıkı döngülerin değil.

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
| `apply` | Birden çok sembol düzenlemesi, otomatik düzeltme, denetim ve ilgili testler tek çağrıda. Hata varsa hiçbir şey yazılmaz veya `--keep` ile bırakılır |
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

- `auto` anlamı koruyan düzeltmedir ve `--fix` ile sorulmadan uygulanır. `maybe` karar ister.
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

Cranelift'i baştan seçmiyorum. Bir karşılaştırmada optimizasyonsuz LLVM'den yalnız %20–35 hızlı derlemiş, tek geçişli bir derleyici ise ondan 16 kat hızlı çıkmış [K22].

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
crates/agent       ctx, apply, tanı, MCP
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
- **Derlem:** Rust, Python ve TypeScript örnekleri Yacel'e çevrilir, özgün sürümle aynı sonucu verdiği sınanır ve açık lisansla yayımlanır. Kaynağı olmayan dillerde ek ön eğitim, ince ayardan daha çok iyileştirmiş [K7].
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

Beklenen kazanç için dış örnek: Android'de Rust kodunun bellek güvenliği açığı yoğunluğu C/C++'a göre yaklaşık 1000 kat düşük, büyük değişikliklerde geri alma oranı yaklaşık 4 kat az, inceleme süresi %25 kısa [K23]. Bunlar Google'ın kendi verileri.

### 12.2 Agent'a özgü riskler

- **Uydurma paketler:** Bir çalışmada 16 model 205.474 farklı var olmayan paket adı üretmiş [K24]. `yacel add` yalnız kayıtlı, özeti sabitlenmiş paketi ekler, çok yeni veya az kullanılan adda onay ister.
- **Kurulum betiği yok.** Derleme sırasında rastgele kod çalışmaz.
- **Testler varsayılan olarak kum havuzunda** koşar, yalnızca bildirilen etkilere erişir.
- **Yetki artışı görünür:** `review`, eklenen her etkiyi en üstte gösterir.

---

## 13. Yol haritası

Takvim vermiyorum, çünkü ekip ve bütçe belli değil. Her faz bir **kapıyla** biter. Kapı geçilmezse sonraki faza başlanmaz. Eşikler öneridir, deney başlamadan kesinleştirilmeli.

### Faz 0: Araçlar tek başına yeter mi?

- Rust için `outline`, `ctx`, `apply` ve sıkı tanı sarmalayıcısı
- `bench/agent` altyapısı ve 12 görevlik pilot, ardından 40 görevlik ölçüm
- Kalan 76 agent dilini yerel hız ve zamanlama açısından tarama

**Kapı 0:** Araçlı Rust, sade Rust'a göre çözülen görev başına maliyeti en az %15 düşürüyor.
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

### Faz 3: Asıl soru, daha az çalışmayla daha çok iş

- Agent zincirinin tamamı, MCP, JSON, HTTP, dosya kütüphaneleri
- Çok dosyalı 40+ görevde tam karşılaştırma

**Kapı 3:** Çözülen görev başına maliyet, *aynı araçlara sahip en iyi rakip dilden* en az %25 düşük ve %95 güven aralığı sıfırı içermiyor.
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

- *Birincil:* çözülen görev başına dolar (başarısız koşuların bedeli dahil)
- *İkincil:* çözme oranı, tur, girdi ve çıktı token'ı, süre, ilk derlemede başarı, düzeltme sonrası bozulan test
- *Yalnız Faz 4:* üretilen kodun hızı

**İstatistik:** Görev ve kol başına en az 5 koşu, görev ve model rastgele etki olarak karma model, eşikler önceden kayıtlı. Tekrarlar şart, çünkü aynı problemde en pahalı ve en ucuz başarılı koşu arasında ortalama 2,39 kat token farkı görülmüş [K3].

**Bütçe tahmini.** Yayımlanmış görev başı maliyetlerle (0,50 dolar [K4], 0,74 dolar [K3]):

| Deney | Koşu | Tahmini tutar |
|---|---|---|
| Pilot: 12 görev × 4 kol × 3 tekrar | 144 | 73–107 dolar |
| Tam: 40 görev × 4 kol × 5 tekrar | 800 | 403–592 dolar |

Tutarlar tek model içindir ve SWE-bench görevlerinden alınmıştır. Her ek model ayrıca eklenir.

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
| Kapsam büyümesi | Yüksek | Yüksek | Kapılar, SMT ve paket deposunun Faz 5'e bırakılması |

---

## 16. Verilecek kararlar

İşe başlamayı engellemezler. Yanıt gelmezse önerilen değer kullanılır.

| Karar | Önerim |
|---|---|
| Dilin adı | Yacel, 1.0'dan önce isim ve marka taraması |
| Lisans | Apache-2.0 veya MIT |
| İlk hedef alan | Sunucu tarafı araçlar ve hız gerektiren modüller. Arayüz ve gömülü sistem değil |
| Faz 0 deney bütçesi | Pilot için tek model, en fazla 110 dolar |
| İnsan okunabilirliği | Korunsun. İnsan yazmasa da inceleyecek |

---

## 17. İlk işler

1. Cargo çalışma alanını ve CI'ı kur.
2. `crates/agent` içinde Rust için `outline` yaz. Hedef: beş kütüphanede kaynağın en fazla %17'si.
3. `rustc` JSON çıktısını 9.2'deki biçime çeviren sarmalayıcıyı yaz.
4. `ctx` için imza + çağrılan + çağıran + test toplayıcısını yaz.
5. `apply` komutunu ve MCP sunucusunu ekle.
6. `bench/agent` koşucusunu yaz: görev, kol, tekrar, token ve maliyet kaydı.
7. 12 pilot görevi seç, gizli testlerini yaz, eşikleri kaydet.
8. Pilotu koş ve Kapı 0 için ilk raporu çıkar.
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

**B.1 Sözdizimi.** Üç fonksiyon: sipariş toplamı (tipli hatalarla), en sık kelimeler, bağımlılık sıralaması. Python, Rust ve Go sürümleri derlenip çalıştırıldı. Yacel sürümü yalnız ayrıştırıldı. cl100k ile sıralama aynı kaldı.

**B.2 İmza oranı.** regex-automata 0.4.19, serde_json 1.0.158, hyper 1.13.1, clap_builder 4.6.10, tokio 1.55.1. `syn` ile gövdeler, testler ve ilk satır dışındaki belge yorumları çıkarıldı. Payda özgün kaynaktır ve yorumları, dosya içi testleri de içerir. Adında "test" geçen dosyalar iki tarafta da yok. Kütüphane bazında aralık %14,2–24,7.

**B.3 Hız.** Her deney 9 koşunun en iyisi, program iki kez çalıştırıldı, tabloda iki koşunun aralığı var. Derleme: `-C opt-level=3 -C target-cpu=x86-64-v3`. Matris 320×320, toplama 4 milyon `i64`, histogram 8 milyon `u32`, graf 10 bin ve 4 milyon düğüm, düzen deneyi 64 baytlık 2 milyon kayıt. Bunlar mikro ölçümlerdir, gerçek uygulamada oranlar farklı olur.

**B.4 Maliyet modeli.** `T` tur, `C0` başlangıç bağlamı, `d` tur başına yeni girdi, `o` tur başına çıktı:

```text
bağlam(t) = C0 + (t−1)·(d + o)
maliyet   = 1·Σ bağlam(t) + 12,5·(C0 + T·d) + 50·T·o
```

Göreli fiyatlar (1 / 12,5 / 50) ve tur sayısı (39) [K3]'ten. Ayar sonucu `C0` = 4.000, `d` = 1.950, `o` = 410, toplam 2,00 milyon token ve %51/27/22 maliyet dağılımı (kaynakta %52/26/22). `C0` = 15.000 alınınca senaryolar en fazla 5 puan oynadı, başa baş noktaları değişmedi. Model, turların birbirine benzediğini ve bağlamın hiç kırpılmadığını varsayar.

---

## Ek C. Kaynaklar

Akademik kaynakların çoğu arXiv sürümünden okundu. "Özetten" notu olanların ayrıntı sayıları otomatik özetten alındı ve alıntılanmadan önce makaleden doğrulanmalı.

- **[K1]** [agentlanguages.dev](https://agentlanguages.dev/), agent dilleri kataloğu (83 proje)
- **[K2]** [VeraBench](https://github.com/aallan/vera-bench) ve [katalogdaki Vera sayfası](https://agentlanguages.dev/languages/vera.md)
- **[K3]** [How Do AI Agents Spend Your Money?](https://arxiv.org/abs/2604.22750)
- **[K4]** [SWE-Pruner](https://arxiv.org/abs/2601.16746)
- **[K5]** [The Best Programming Language for Tokenmaxxing](https://arxiv.org/abs/2607.22807). Çözüm dosyası payı özetten
- **[K6]** [zerolang deposu](https://github.com/vercel-labs/zerolang) ve [katalogdaki Zero sayfası](https://agentlanguages.dev/languages/zero.md)
- **[K7]** [No Resource, No Benchmarks, No Problem?](https://arxiv.org/abs/2606.16827). Tablolar özetten
- **[K8]** [From LLMs to Agents in Programming](https://arxiv.org/abs/2601.12146). Arama özetinden
- **[K9]** [Type-Constrained Code Generation with Language Models](https://arxiv.org/abs/2504.09246), PLDI 2025. Arama özetinden
- **[K10]** [Statically Contextualizing LLMs with Typed Holes](https://arxiv.org/abs/2409.00921), OOPSLA 2024. Arama özetinden
- **[K11]** [LLMs are bad at returning code in JSON](https://aider.chat/2024/08/14/code-in-json.html), 2024. Arama özetinden
- **[K12]** [When Names Disappear](https://arxiv.org/abs/2510.03178)
- **[K13]** [A Language For Agents](https://lucumr.pocoo.org/2026/2/9/a-language-for-agents/), Armin Ronacher. Deneyime dayalı görüş yazısı
- **[K14]** [When Constraints Backfire](https://arxiv.org/abs/2606.21619). Aynı çalışmada *eksiksiz* kısıtlayıcı %54'e kadar iyileştirmiş
- **[K15]** [AlgoVeri](https://arxiv.org/abs/2602.09464), ICML 2026. Arama özetinden
- **[K16]** [Perceus: Garbage Free Reference Counting with Reuse](https://www.microsoft.com/en-us/research/publication/perceus-garbage-free-reference-counting-with-reuse/). Arama özetinden
- **[K17]** [Vale: Generational References](https://vale.dev/blog/generational-references). Yazarın kendi ölçümü, arama özetinden
- **[K18]** [Native Implementation of Mutable Value Semantics](https://arxiv.org/abs/2106.12678), Hylo'nun dayandığı model. Arama özetinden
- **[K19]** [Agentic Auto-Scheduling (ComPilot)](https://arxiv.org/abs/2511.00592), PACT 2025. Doğrudan kod karşılaştırması özetten
- **[K20]** [AI Coding Agents Need Better Compiler Remarks](https://arxiv.org/abs/2604.13927). Tek model, 7B
- **[K21]** [Retrofitting spatial safety](https://security.googleblog.com/2024/11/retrofitting-spatial-safety-to-hundreds.html), Google. Arama özetinden
- **[K22]** [Compile-Time Analysis of Compiler Frameworks for Query Compilation](https://home.cit.tum.de/~engelke/pubs/2403-cgo.pdf), CGO 2024. Arama özetinden
- **[K23]** [Rust in Android: move fast and fix things](https://blog.google/security/rust-in-android-move-fast-fix-things/), Google 2025. Arama özetinden
- **[K24]** [We Have a Package for You!](https://www.usenix.org/conference/usenixsecurity25/presentation/spracklen), USENIX Security 2025. Arama özetinden
