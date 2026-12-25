# Hearts of Copper

Историческая стратегия о Второй мировой войне (1936–1948) в духе **Hearts of Iron 1** с упрощённым слоем экономики и населения из **Victoria**, на движке **Bevy 0.20**.

## Архитектура

```
crates/
  hoc_data    — схемы данных (RON/serde), валидация, локализация Fluent (RU/EN)
  hoc_sim     — детерминированная симуляция без рендера (bevy_ecs, fixed, rand_pcg, pathfinding, postcard + zstd)
  hoc_client  — клиент на Bevy 0.20 (2D, bevy_egui, bevy-inspector-egui, bevy_common_assets)
  hoc_tools   — CLI-генератор карты (shapefile, geo, image, imageproc, voronoice)
assets/
  data/       — RON-контент (горячая перезагрузка)
  localization/ — строки Fluent (.ftl) для en и ru
  map/        — данные карты (будущие производные CShapes — под отдельной лицензией CC-BY-NC-SA)
```

## Команды

```bash
# Проверка форматирования, линтер и тесты
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Запуск клиента (из корня репозитория, чтобы подхватился каталог assets/)
cargo run -p hoc_client

# Запуск генератора карты (каркас)
cargo run -p hoc_tools
```

Сборки под Windows автоматически собираются в GitHub Actions ([.github/workflows/ci.yml](.github/workflows/ci.yml)), выкладываются артефактом `hearts-of-copper-windows` и публикуются в **GitHub Releases** (тег `dev-latest` обновляется при каждом пуше в `main`, постоянные релизы — при пуше тегов `v*`).

## Лицензии

- Исходный код: **AGPL-3.0-only** ([LICENSE](LICENSE)).
- Будущие файлы карты, производные от CShapes: **CC-BY-NC-SA 4.0** (см. [assets/map/LICENSE.md](assets/map/LICENSE.md)).