# Yacel

Yapay zekâ agent'larının daha hızlı ve daha az hatayla kod yazması için bir sistem. Uzun vadeli tasarım: [PLAN.md](PLAN.md).

Şu an hazır olan kısım **Faz 0 aracı**: mevcut Rust projelerinde çalışan `yacel` komutu. İki soruyu yanıtlar:

- Bu değişiklik kodun **davranışını** gerçekte nasıl değiştirdi?
- Hatalı olsaydı **testler fark eder miydi?**

## Kurulum

```sh
cargo install --path crates/yacel
```

Rust 1.89 veya üstü ve git gerekir. İnternet, hesap ve ücret gerekmez.

## Kullanım

Kod değiştikten sonra, commit etmeden önce, projenin klasöründe:

```sh
yacel verify
```

```text
compile ok
tests 6 passed, 0 failed
shipping src/lib.rs:30  (uses changed `FREE_SHIPPING`)
  DIFFERS on 59 of 1000 inputs | tests catch 4 of 5 deliberate faults
  59 inputs, e.g. total=90
    was 15
    now 0
```

Testler geçti ama 90 liralık siparişin kargosu ücretsiz oldu. İstenen buysa sorun yok, değilse hata testten önce bulundu.

| Komut | Ne yapar |
|---|---|
| `yacel verify` | Derler, testleri çalıştırır, davranışı karşılaştırır, testlerin gücünü ölçer |
| `yacel check [--fix]` | Derleme hatalarını kısa biçimde verir. `--fix` yalnızca kesin düzeltmeleri uygular |
| `yacel diff [FN]` | Eski ve yeni sürümü aynı rastgele girdilerle çalıştırıp farkı gösterir |
| `yacel strength [FN]` | Kodu bilerek bozar, testlerin fark etmediği bozmaları örnek girdiyle listeler |
| `yacel outline [YOL\|AD]` | Gövdeler olmadan imzaları ve türleri verir |
| `yacel mcp` | Yukarıdaki komutları yapay zekâ agent'ına araç olarak sunar |

Bütün seçenekler için `yacel help`.

### Agent'a bağlamak (MCP)

Claude Code'da, projenin klasöründe bir kez:

```sh
claude mcp add yacel -- yacel mcp
```

Bağlantıyı `claude mcp list` ile kontrol edebilirsiniz. Projede çalışan herkes kullansın isterseniz `--scope project` ekleyin; ayar depodaki `.mcp.json` dosyasına yazılır.

MCP destekleyen diğer programlarda ayar genellikle şöyledir:

```json
{ "mcpServers": { "yacel": { "command": "yacel", "args": ["mcp", "-C", "/proje/klasoru"] } } }
```

- Agent beş aracı doğrudan görür: `verify`, `check`, `diff`, `strength`, `outline`. Ne zaman kullanacağını sunucu anlatır, ayrıca yönerge yazmanız gerekmez.
- Sunucu açılınca ilk karşılaştırmayı arka planda, düşük öncelikle hazırlar. Bunu yalnızca tek paketli ve daha önce derlenmiş bir projede yapar, çünkü derlemek projenin derleme betiğini de çalıştırır.
- Agent proje klasörünün dışında çalışamaz ve `--pure` seçeneğini veremez. Bir kütüphaneye siz kefil oluyorsanız sunucu komutuna ekleyin: `yacel mcp --pure syn`.
- Testler 90 saniye sonuç vermezse durdurulur ve takılan test bildirilir (`--hang`).
- Vazgeçilen çağrı, başlattığı bütün süreçlerle birlikte sonlanır.

### MCP olmadan tanıtmak

Projenin `CLAUDE.md` veya `AGENTS.md` dosyasına şunu eklemek yeterlidir:

```text
Read signatures with `yacel outline PATH` before opening large files.
After editing Rust code run `yacel verify`. For every DIFFERS decide whether the change
was intended; fix it if not. Turn each "unnoticed" example into a test. Treat
NOT COMPARED and NOT MEASURED as unchecked, and say so in the summary.
```

## Nasıl çalışır

1. Eski sürüm git'ten, yeni sürüm çalışma klasöründen `target/yacel` altına kopyalanır. Kendi dosyalarınız değişmez. Tek istisna `check --fix`.
2. Her fonksiyon için parametre türlerinden girdi üretilir. Koddaki sabitler, testlerdeki ve belgelerdeki örnek değerler de kullanılır.
3. İki sürüm aynı girdilerle ayrı süreçlerde çalışır. Dönen değer, değişen `&mut` parametreler, çökme ve takılma karşılaştırılır.
4. Her şey iki kez çalıştırılır. Sonucu çalıştırmadan çalıştırmaya değişen girdiler ayrıca bildirilir.

## Ölçümler

| Soru | Sonuç |
|---|---|
| Gerçek düzeltmeleri görüyor mu? | 25 açık kaynak projedeki 31 sürüm güncellemesinin **18'inde** davranış farkı gösterdi. Araç bu projelere göre ayarlanmadı |
| Değişen fonksiyonların kaçı karşılaştırılabiliyor? | Aynı güncellemelerde 451 fonksiyonun 190'ı, **%42** |
| Yanlış alarm veriyor mu? | 33 kütüphane kendisiyle karşılaştırıldı. 1.846 karşılaştırmada **0** |
| Karşılaştırabildiği fonksiyonda hatayı kaçırıyor mu? | Bilerek yapılan hataların yaklaşık **%91'ini** gördü |

Yani araç bir fark gösterdiğinde güvenilirdir, ama gerçek değişikliklerin yarıdan fazlasında bazı fonksiyonlara bakamaz ve bunu `NOT COMPARED` diye yazar. Yöntem ve sınırlar PLAN.md'nin Ek B.6 ve B.7 bölümlerinde.

**Agent'ları hızlandırıyor mu? İlk ölçüme göre hayır.** 11 gerçek görevde Claude, `yacel` ile de onsuz da hepsini çözdü ve `yacel` ile %17 daha uzun sürdü. Görev başına tek oturum olduğu için bu bir eğilimdir. Ayrıntılar PLAN.md, Ek B.9.

## Sınırlar

- **Saf hesap kodunda güçlü, uygulama kodunda zayıftır.** Dosya, süreç ve dış kütüphane türleriyle dolu bir projede (bu aracın kendi kodu) fonksiyonların yalnızca %15'i karşılaştırılabildi.
- **"same" kanıt değildir.** Yalnızca denenen girdilerde fark görülmediğini söyler.
- Dosya, ağ, süreç veya saat kullanan ve `async` olan fonksiyonlar çalıştırılmaz. Bunlar `NOT COMPARED` diye nedeniyle birlikte yazılır.
- Bu süzgeç kaynak koda bakar, tür çözümlemesi yapmaz. Bağımlılıkların kaynağını da okur: dosyaya, ağa, sürece, yabancı fonksiyona veya assembly'ye hiç dokunmayan kütüphaneyi saf sayar. Bunun dışında güvendiği kütüphanelerin listesi `effects.rs` içindedir. `--pure AD` ile eklediğiniz kütüphaneye siz kefil olursunuz.
- Bu makinede derlenmeyen kod (`#[cfg(windows)]` gibi) karşılaştırılmaz. Değiştiyse `NOT VERIFIED` diye yazılır.
- `verify` ve `strength` projenin kendi testlerini çalıştırır. `strength` bunları bozulmuş hesap koduyla çalıştırır. Testleriniz gerçek dosya siliyor veya canlı bir sisteme bağlanıyorsa bu komutları kullanmayın.
- Belge testleri (`cargo test --doc`) test gücüne sayılmaz.
