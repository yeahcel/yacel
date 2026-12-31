# Agent deneyi

Soru: Claude, `yacel` ile gerçek bakım işlerini daha hızlı ve daha az hatayla mı bitiriyor?

```sh
cargo build --release                                  # ölçülecek araç
python3 bench/agent/run.py check bytesize-2.7.0        # görevi doğrular, model kullanmaz
python3 bench/agent/run.py run bytesize-2.7.0 --model MODEL   # iki oturum çalıştırır, kullanım hakkınızdan harcar
python3 bench/agent/run.py judge bytesize-2.7.0        # duran oturumları yeniden değerlendirir, model kullanmaz
```

- **Görev:** Açık kaynak bir projenin gerçek bir güncellemesi. Agent eski sürümü ve ne istendiğini görür. Yeni sürümün testlerini görmez, onlarla değerlendirilir.
- **Kollar:** `R0` standart araçlar, `R1` bunlara ek olarak `yacel` MCP sunucusu. Model, yönerge ve sınırlar aynıdır.
- **Sıra:** Oturumlar arka arkaya çalışır. Her kol eşit sayıda önce gelir, hangi görevde olduğunu `--seed` belirler.
- **Sonuç:** Her oturum `--work` klasöründeki `results.jsonl` dosyasına bir satır yazar. Konuşmanın tamamı ve değişiklik de orada kalır.

| Alan | Anlamı |
|---|---|
| `solved` | Gizli testlerin hepsi geçti, eskiden geçen hiçbir test bozulmadı, süre aşılmadı |
| `silent_error` | Agent "bitti" dedi, kendi görebildiği testler geçti, ama gizli testler kaldı |
| `secs`, `tool_secs` | Toplam süre ve bunun araç beklenen kısmı |
| `list_price_usd` | Liste fiyatıyla karşılığı. Abonelikte ayrıca ücret değildir |
| `unstable` | Rastgele girdi kullanan ve ara sıra gerçek çözümde de kalan testler. Hata sayılmaz, ama yazılır |
| `suspicious` | Cevabın dışarıdan alınmış olabileceğini gösteren komutlar. Doluysa oturum elle incelenmeli |

## İlk turun kuralı

Tur başlamadan yazıldı (31 Aralık 2026).

- **Görevler:** Havuzdan kurayla seçilen 11 değişiklik (çekirdek 20261231, kütüphane başına bir). `bytesize` koşucuyu sınamakta kullanıldığı için sayılmaz.
- **Oturum:** Görev başına her kolda bir, toplam 22. Süre sınırı 20 dakika, tutar sınırı liste fiyatıyla 5 $.
- **Ölçüler:** Çözülen görev, sessiz hata, süre. Çözülmeyen görevin süresi 20 dakika sayılır. Süre oranı görev görev hesaplanır, geometrik ortalaması alınır.
- **Karar:** R1 en az %20 daha kısa sürer ve R0'dan fazla sessiz hata yapmazsa üç tekrarlı tam pilota geçilir. Aksi hâlde önce nedenleri incelenir.
- 11 çift bir eğilimi gösterir, kanıt sayılmaz.

**Sonuç:** Koşul sağlanmadı. İki kol da 11 görevi çözdü, R1 %17 daha uzun sürdü. Ayrıntılar PLAN.md, Ek B.9.

Agent'ın ağ erişimi engellenmez, yalnızca web araçları verilmez ve şüpheli komutlar kaydedilir. Aday projeler `pool.json` içindedir.
