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
  DIFFERS on 7 of 1000 inputs | tests catch 4 of 5 deliberate faults
  7 inputs, e.g. total=97
    was 15
    now 0
```

Testler geçti ama 97 liralık siparişin kargosu ücretsiz oldu. İstenen buysa sorun yok, değilse hata testten önce bulundu.

| Komut | Ne yapar |
|---|---|
| `yacel verify` | Derler, testleri çalıştırır, davranışı karşılaştırır, testlerin gücünü ölçer |
| `yacel check [--fix]` | Derleme hatalarını kısa biçimde verir. `--fix` yalnızca kesin düzeltmeleri uygular |
| `yacel diff [FN]` | Eski ve yeni sürümü aynı rastgele girdilerle çalıştırıp farkı gösterir |
| `yacel strength [FN]` | Kodu bilerek bozar, testlerin fark etmediği bozmaları örnek girdiyle listeler |
| `yacel outline [YOL\|AD]` | Gövdeler olmadan imzaları ve türleri verir |

Bütün seçenekler için `yacel help`.

### Agent'a tanıtmak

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

20 gerçek kütüphanede:

- 735 fonksiyonun 573'ü karşılaştırılabildi, **yanlış alarm çıkmadı**.
- Testlerin yakaladığı gerçek hataların yaklaşık **%91'ini** `diff` test çalıştırmadan gördü.

Yöntem ve bu sayıların sınırları PLAN.md'nin Ek B.6 bölümünde. Aracın agent'ları gerçekten hızlandırıp hızlandırmadığı **henüz ölçülmedi**.

## Sınırlar

- **Saf hesap kodunda güçlü, uygulama kodunda zayıftır.** Dosya, süreç ve dış kütüphane türleriyle dolu bir projede (bu aracın kendi kodu) fonksiyonların yalnızca %13'ü karşılaştırılabildi.
- **"same" kanıt değildir.** Yalnızca denenen girdilerde fark görülmediğini söyler.
- Dosya, ağ, süreç veya saat kullanan ve `async` olan fonksiyonlar çalıştırılmaz. Bunlar `NOT COMPARED` diye nedeniyle birlikte yazılır.
- Bu süzgeç kaynak koda bakar, tür çözümlemesi yapmaz. Tanıdığı saf kütüphanelerin listesi `effects.rs` içindedir. `--pure AD` ile eklediğiniz kütüphaneye siz kefil olursunuz.
- `verify` ve `strength` projenin kendi testlerini çalıştırır. `strength` bunları bozulmuş hesap koduyla çalıştırır. Testleriniz gerçek dosya siliyor veya canlı bir sisteme bağlanıyorsa bu komutları kullanmayın.
- Belge testleri (`cargo test --doc`) test gücüne sayılmaz.
