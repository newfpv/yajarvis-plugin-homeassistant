# Home Assistant

**Официальный плагин [YaJarvis](https://github.com/newfpv/YaJarvis)** · Rust · v1.2.7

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

## Уборка комнат

Просьбы об уборке используют сохранённые привязки комнат Home Assistant. Если Home Assistant принял команду для скрипта, а за 5 секунд пылесос не подтвердил запуск, Джарвис сообщит, что команда принята и начало уборки пока не подтверждено. Робот может ещё готовиться. Перед повторной командой проверьте его статус. Статус «убирает» сам по себе не доказывает, что робот попал в нужную комнату.

## Кнопки устройства

Кнопки устройства, если вы их не исключили, видны ассистенту вместе с ним: «Поверни камеру вправо» работает без названия сущности.

## Установка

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
build.sh         сборка arm64, armv7 и android
.github/         тесты, сборка и релиз по тегу
```

## Разработка

```sh
cargo test --locked --workspace   # тесты
sh build.sh                       # dist/jarvis-plugin-arm64.zip и jarvis-plugin-armv7.zip
PLUGIN_ARCHES=android sh build.sh # dist/jarvis-plugin-android-arm64.zip (Станция Макс)
```

Для `build.sh` нужны Rust, [zig](https://ziglang.org) и `cargo-zigbuild` (musl-таргеты arm64/armv7).
Для android-таргета (`PLUGIN_ARCHES=android`) вместо zig нужен Android NDK — укажите `ANDROID_NDK_HOME`;
профиль сборки при этом облегчается (opt-level=1, без fat-LTO), чтобы плагину на колонке хватало скорости.

**Выпуск версии.** Поднимите `version` в `plugin.json` и отправьте тег:

```sh
git tag v1.2.3 && git push origin v1.2.3
```

GitHub Actions соберёт архив и `SHA256SUMS` и опубликует релиз. Версию в каталоге обновите в
[`plugins/index.json`](https://github.com/newfpv/YaJarvis/blob/main/plugins/index.json) ядра.

Свой плагин можно начать с этого репозитория — как писать плагины, рассказано в [PLUGIN-AGENT.md](https://github.com/newfpv/YaJarvis/blob/main/docs/PLUGIN-AGENT.md).

## Лицензия

MIT
