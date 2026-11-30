<div align="center">
  <img src="../../resources/app-icon/rmail-masked.png" width="88" alt="Логотип rmail">
  <h1 align="center">
    rmail
  </h1>
  <p>
    <a href="../../README.md">English</a> · <strong>Русский</strong>
  </p>
  <div align="center">
    <h3>Нативный клиент почты, календаря и контактов</h3>
    <p>Написан на Rust и Slint. Без WebView и без браузерного движка за вашими входящими.</p>
  </div>
  <p>
    <a href="https://github.com/denisotree/rmail/releases">Скачать</a> ·
    <a href="https://github.com/denisotree/rmail/issues">Сообщить о проблеме</a> ·
    <a href="../../CONTRIBUTING.md">Участвовать</a>
  </p>
  <p>
    <a href="../../LICENSE"><img src="https://img.shields.io/github/license/denisotree/rmail?style=flat&label=license&color=2563eb" alt="Лицензия: AGPL-3.0"></a>
    <a href="https://github.com/denisotree/rmail/releases"><img src="https://img.shields.io/github/v/release/denisotree/rmail?display_name=tag&include_prereleases&sort=semver&style=flat&label=release&color=0ea5e9" alt="Последний выпуск"></a>
    <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/language-Rust%201.95%2B-dea584?style=flat" alt="Язык: Rust 1.95+"></a>
    <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Android%20%7C%20iOS-475569?style=flat" alt="Платформы: macOS, Linux, Android, iOS">
  </p>
</div>

rmail основан на Flectar Mail. Flectar не выпускает и не поддерживает rmail.

rmail — лёгкий нативный клиент для почты, календарей и контактов. Он быстро
открывается, остаётся отзывчивым и использует мало памяти.

## Возможности

| Возможность | Что она даёт |
| --- | --- |
| **Работает с вашими аккаунтами** | Gmail и службы на стандартных протоколах: IMAP, POP3, SMTP, JMAP, CalDAV и CardDAV. |
| **Офлайн по замыслу** | Почта и календарь хранятся локально и остаются полезными без подключения. |
| **Всё в одном месте** | Почта, календари, контакты и файлы в одном приложении. |
| **Приватность по умолчанию** | Удалённые изображения блокируются, пока вы их не разрешите, поэтому трекинговые пиксели не сообщают, когда вы прочитали письмо. |
| **Без WebView** | HTML и CSS писем отображает нативный конвейер на Rust с помощью [Blitz](https://github.com/DioxusLabs/blitz); скрипты из писем не запускаются. |
| **Для любого экрана** | Один интерфейс масштабируется от окна на компьютере до телефона. |

Подробнее о возможностях — в [docs/features.md](../features.md): цепочки писем,
вкладки, профили и цвета аккаунтов, подписи и OpenPGP, хранилище и резервные
копии, импорт аккаунтов и почты и другое.

> [!WARNING]
> Отображение HTML-писем — самая экспериментальная часть rmail. Письма со
> сложной или необычной разметкой и CSS могут отображаться некорректно. Если
> так случилось, [сообщите об этом](https://github.com/denisotree/rmail/issues).
> О [движке и режимах CPU и GPU](../features.md#html-rendering) рассказано в
> руководстве по возможностям.

## Установка

rmail находится в разработке и пока не является стабильным. Предварительные
сборки публикуются в [GitHub Releases](https://github.com/denisotree/rmail/releases).

| Платформа | Загрузка | Примечания |
| --- | --- | --- |
| macOS | ZIP приложения или DMG | |
| iOS (iPhone и iPad) | TestFlight | |
| Android | Подписанный APK | Предварительные и стабильные выпуски используют одну идентичность приложения. |
| Linux x64 и arm64 | AppImage, `.deb`, `.rpm`, пакет Flatpak или tarball | Нужно хранилище ключей с поддержкой Secret Service. Пакет Flatpak устанавливается вручную. |

Пользователи Arch Linux могут поставить пакет
[`rmail-bin`](https://aur.archlinux.org/packages/rmail-bin) из AUR:

```sh
yay -S rmail-bin
# или без помощника:
git clone https://aur.archlinux.org/rmail-bin.git && cd rmail-bin && makepkg -si
```

Вход в Gmail работает в сборках со встроенными ключами приложения OAuth. В
сборках без них вход в Gmail отключён: используйте значок шестерёнки
**Настройки входа** на экране приветствия, чтобы добавить собственную
регистрацию приложения Google, либо подключите аккаунт IMAP, POP3 или JMAP.

В [руководстве по установке](../install.md) описаны команды установки,
хранилище ключей и портал рабочего стола в Linux, особенности Flatpak и RPM,
проверка загрузок, подпись сборок Android и установка на iOS.

## Сборка из исходного кода

Установите [Rust](https://rustup.rs/) (1.95 или новее) и выполните:

```bash
cargo run --bin rmail
```

В [CONTRIBUTING.md](../../CONTRIBUTING.md) перечислены проверки перед запросом
на слияние, а в [архитектуре платформ](../../platform/README.md) описано
устройство кода.

## Происхождение

rmail начинался как форк [Flectar Mail](https://github.com/flectar/mail). Он
сохраняет уведомления об авторских правах Flectar и лицензию AGPL-3.0-only; см.
[LICENSING.md](../../LICENSING.md).

## Как принять участие

| Тема | Подробности |
| --- | --- |
| **Доступность** | Управление с клавиатуры, светлая и тёмная темы и гибкие варианты интерфейса; работа над доступностью продолжается. Текущие возможности, ограничения тестирования и порядок сообщения о препятствиях описаны в [ACCESSIBILITY.md](../../ACCESSIBILITY.md). |
| **Безопасность** | Сообщайте об уязвимостях конфиденциально, как описано в [SECURITY.md](../../SECURITY.md), и не публикуйте сведения о них в открытых обсуждениях проблем. |
| **Лицензия** | Распространяется по лицензии [GNU Affero General Public License v3](../../LICENSE). Практические подробности приведены в [обзоре лицензирования](../../LICENSING.md). |
| **Участие** | Как участвовать в развитии проекта, включая переводы, описано в [CONTRIBUTING.md](../../CONTRIBUTING.md). |

## Благодарности

rmail существует благодаря работе этих проектов и их участников:

- [Flectar Mail](https://github.com/flectar/mail) — проект, на котором основан rmail.
- [Slint](https://slint.dev/) — инструментарий нативного интерфейса.
- [Blitz](https://github.com/DioxusLabs/blitz) — движок HTML/CSS на Rust от команды Dioxus, обеспечивающий отображение писем.
