# Home Assistant

**Официальный плагин [YaJarvis](https://github.com/newfpv/YaJarvis)** · Rust · v1.2.3 (prebeta)

Устройства, сцены и уборка комнат. Скрипты и автоматизации Джарвис создаёт голосом прямо в вашем HA.

[![release](https://img.shields.io/github/v/release/newfpv/yajarvis-plugin-homeassistant?color=23232e&labelColor=14141b&style=flat-square)](https://github.com/newfpv/yajarvis-plugin-homeassistant/releases/latest)
[![build](https://img.shields.io/github/actions/workflow/status/newfpv/yajarvis-plugin-homeassistant/release.yml?label=build&color=23232e&labelColor=14141b&style=flat-square)](https://github.com/newfpv/yajarvis-plugin-homeassistant/actions)
[![license](https://img.shields.io/badge/license-MIT-23232e?color=23232e&labelColor=14141b&style=flat-square)](LICENSE)

## Что умеет

- Управление устройствами и сценами Home Assistant голосом.
- Уборка выбранных комнат.
- Скрипты и автоматизации, созданные голосом, сразу появляются в редакторе HA.
- Фразы из автоматизаций с триггером «Предложение» работают сразу после «Джарвис» (вместе с плагином «Быстрые фразы»).

## Примеры

| Скажите | Что будет |
|---|---|
| «Выключи свет в зале» | Выполнено локально |
| «В спальню отправь пылесос» | Запрос уборки через привязку спальни |
| «Каждый день в 7 включай чайник» | Автоматизация создана |

## Проверка prebeta

В тестовой версии 1.2.3 просьбы об уборке комнаты используют сохранённые привязки Home Assistant. Если робот остался на базе и подтверждения запуска нет, Джарвис предупредит об этом. Статус «убирает» сам по себе не доказывает, что робот попал в нужную комнату.

Для проверки возьмите ZIP Home Assistant из комплекта dev.65 для архитектуры своей колонки. После обновления ядра выберите «Плагины → Каталог → Плагин из файла» и загрузите ZIP без распаковки. Ядро проверит контрольную сумму архива.

## Установка опубликованной версии

1. Откройте панель колонки с YaJarvis 0.10.0 или новее.
2. **Плагины → Каталог → Home Assistant → Установить.**

Колонка скачает архив из [последнего релиза](https://github.com/newfpv/yajarvis-plugin-homeassistant/releases/latest), сверит `SHA256SUMS` и дальше будет обновлять плагин сама.

## Настройки

Настраивается на странице плагина в панели: «Плагины» → «Home Assistant». Там же вход в аккаунт, если он нужен.

## Доступ

- Отдельный процесс, общается с ядром по JSON-RPC через stdin/stdout.

## Как устроен

```
plugin.json      манифест: id, версия, права
lib/             логика плагина (библиотека)
plugin/src/      процесс плагина: JSON-RPC с ядром
build.sh         сборка arm64 и armv7
.github/         тесты, сборка и релиз по тегу
```

## Разработка

```sh
cargo test --locked --workspace   # тесты
sh build.sh                       # dist/jarvis-plugin-arm64.zip и jarvis-plugin-armv7.zip
```

Для `build.sh` нужны Rust, [zig](https://ziglang.org) и `cargo-zigbuild`.

**Выпуск версии.** Поднимите `version` в `plugin.json` и отправьте тег:

```sh
git tag v1.2.3 && git push origin v1.2.3
```

GitHub Actions соберёт архив и `SHA256SUMS` и опубликует релиз. Версию в каталоге обновите в
[`plugins/index.json`](https://github.com/newfpv/YaJarvis/blob/main/plugins/index.json) ядра.

Свой плагин можно начать с этого репозитория — как писать плагины, рассказано в [PLUGIN-AGENT.md](https://github.com/newfpv/YaJarvis/blob/main/docs/PLUGIN-AGENT.md).

## Лицензия

MIT
