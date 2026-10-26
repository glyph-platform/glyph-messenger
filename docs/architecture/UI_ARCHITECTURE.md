# Glyph UI Architecture: Declarative MVI Navigation & FSD

> **Document Status**: Production Architecture & System Guide  
> **Current Revision**: October 2026 (Updated after FSD migration commit `9640483` and `lawn-ui` integration `3400c0f`)  
> **Core Stack**: Rust 2024 (1.91+), `gpui`, `lawn-ui`, `gpui-transit`, `redb`.

---

## 1. Executive Summary & Design Principles

Архитектура интерфейса Glyph построена на принципах **Feature-Sliced Design (FSD)**, однонаправленного потока данных **Model-View-Intent (MVI)** и декларативной навигации через **`gpui-transit`**.

### Ключевые архитектурные свойства:
1. **Локализованная реактивность (No Blast Radius):**
   - Устранен глобальный перерендер всего окна при локальных событиях (набор текста, обновление статусов, видеопотоки).
   - Потоковое видео звонков изолировано в `call_model`, не затрагивая дерево координатора.
2. **Декомпозиция состояния (God Object Elimination):**
   - Файл `state.rs` декомпозирован с 2058 до 405 строк; бизнес-логика срезов вынесена в специализированные расширения `app_ext.rs` по фичам.
   - Устранен антипаттерн `Deref`/`DerefMut` на `GlyphApp`; доступ к состоянию осуществляется через явный метод `app.state()`.
3. **Декларативная иерархия навигации (`gpui-transit`):**
   - Центральная область: `SlotNavigator<ChatRoomRoute, ChatRoomFeature>` с кэшированием активных диалогов.
   - Правый инспектор: `StackNavigator<InspectorRoute, InspectorHost>` с поддержкой стека переходов и автоматического возврата фокуса (`pop_and_focus`).
   - Модальные окна: `OverlayNavigator<DialogRoute, DialogHost>` с удержанием фокуса и закрытием по `Escape`.
4. **Унифицированная дизайн-система (`lawn-ui`):**
   - Замена устаревшего монолитного крейта `glyph-ui` на современную компонентную библиотеку `lawn-ui` с семантической палитрой Luma и поддержкой системной темы.

---

## 2. Иерархия слоев и архитектурный обзор

```mermaid
flowchart TD
    subgraph CoreEngine ["1. Core Backend & Storage"]
        Core["glyph-core Session"]
        Cmds["mpsc::Sender<AppCommand>"]
        Events["async_channel::Receiver<AppEvent>"]
        Store["glyph-store (redb SSOT)"]
        Core <--> Cmds & Events
        Core <--> Store
    end

    subgraph AppCoordinator ["2. App Shell & Coordinator (GlyphApp)"]
        NavRail["Shell: NavigationRail (54px)"]
        TitleBar["Shell: TitleBar & Status Capsules (40px)"]
        MainLayout["Shell: MainLayout (Resizable Splitters)"]
        Routes["routes.rs: AppPage, ChatRoomRoute, InspectorRoute, DialogRoute"]
        
        Events --> GlyphApp
        GlyphApp --> MainLayout
    end

    subgraph FSD_Features ["3. Feature Slices (crates/glyph/src/app/features/)"]
        ChatList["chat_list: списки диалогов, контактов, поиск"]
        ChatRoom["chat_room: история сообщений, composer, звонки"]
        Calls["calls: HUD, видеосетка, совместное медиа"]
        Inspector["inspector: профили, информация о группе, медиа"]
        Settings["settings: аудио/видео, FFmpeg, сервер, тема"]
        Network["network: топология узлов, пиры"]
        Vault["vault: вложения, медиатека"]
    end

    subgraph FSD_Dialogs ["4. Modal Overlays (crates/glyph/src/app/dialogs/)"]
        DialogHost["DialogHost: AddContact, NewGroup, Backup, ClearData, Profiles"]
    end

    MainLayout --> NavRail
    MainLayout --> ChatList
    MainLayout --> ChatRoom
    MainLayout --> Inspector
    GlyphApp --> DialogHost
```

---

## 3. Навигационные примитивы (`gpui-transit`)

### A. Центральная панель сообщений: `SlotNavigator`
Служит для отображения активного диалога с сохранением состояния ввода и положения прокрутки:

```rust
#[derive(Clone, PartialEq, Eq, Hash, Debug, NavRoute)]
pub struct ChatRoomRoute(pub ChatId);

// В MVI Store:
pub chat_slots: SlotNavigator<ChatRoomRoute, ChatRoomFeature>,
```

- **Память и поведение**: при смене чата комната помещается в LRU-кэш (до 8 комнат). При возврате в чат восстанавливаются буфер ввода и позиция `uniform_list`.
- **Персистентность**: долгосрочные черновики выносятся в дисковый `DraftStore` (по ключу `ChatId`), устраняя потерю текста при вытеснении из LRU-слота.

### B. Правая инспектор-панель: `StackNavigator`
Управляет детальным просмотром информации о контактах, группах и медиа:

```rust
#[derive(Clone, PartialEq, Eq, Hash, Debug, NavRoute)]
pub enum InspectorRoute {
    PeerProfile(EndpointId),
    GroupInfo(ChatId),
    SharedMedia(ChatId),
}
```

- **Стек переходов**: клик по участнику внутри `GroupInfo` помещает в стек `InspectorRoute::PeerProfile(endpoint)`.
- **Возврат фокуса**: кнопка «Назад» (`Back`) извлекает верхний экран через `pop_and_focus()`, возвращая фокус на вызвавший элемент.

### C. Модальные диалоги: `OverlayNavigator`
Обеспечивает декларативное открытие модальных поверхностей без императивных хаков:

```rust
#[derive(Clone, PartialEq, Eq, Hash, Debug, NavRoute)]
pub enum DialogRoute {
    AddContact,
    NewGroup,
    UserProfile,
    PeerProfile(EndpointId),
    GroupInfo(ChatId),
    Backup,
    ClearData,
}
```

- Автоматическое удержание фокуса внутри диалога (Focus Trap).
- Затемнение фона (Backdrop) с закрытием по клику вне формы.
- Перехват клавиши `Escape` с детерминированным возвратом фокуса на триггер.
- Клавиша `Enter` привязана к операции подтверждения формы (`on_commit`).

---

## 4. Организация кодовой базы (FSD структура)

Реальная файловая структура приложения в `crates/glyph/src/app/`:

```text
crates/glyph/src/app/
├── mod.rs                       # Координатор GlyphApp, инициализация окна и подписок
├── routes.rs                    # Маршруты навигации: AppPage, ChatRoomRoute, InspectorRoute, DialogRoute
├── state.rs                     # Состояние приложения (декомпозировано до 405 строк)
├── status.rs                    # Пользовательские статусы присутствия
├── actions.rs                   # Регистрация глобальных экшенов и шорткатов
├── mvi/                         # Инфраструктура Model-View-Intent
│   ├── store.rs                 # MVI Store, координация слотов и оверлеев
│   ├── model.rs                 # AppState, навигация, данные сессии
│   ├── intent.rs                # Доменные интенты (AppIntent)
│   ├── reducer.rs               # Чистые редьюсеры состояния
│   └── effect.rs                # Побочные эффекты Tokio/GPUI
├── shell/                       # Каркас рабочего пространства (App Shell)
│   ├── mod.rs                   # Экспорт shell-компонентов
│   ├── navigation_rail.rs       # Вертикальный рейл переключения разделов (54px)
│   ├── layout/                  # Компоновка окон и сплиттеры
│   │   ├── main_layout.rs       # Трехпанельный адаптивный лейаут с сохранением геометрии
│   │   └── mod.rs
│   └── title_bar/               # Системный и кастомный заголовок окна (40px)
│       ├── mod.rs
│       ├── capsule.rs           # Статус-капсула звонка и сети
│       ├── sync_status.rs       # Индикатор состояния синхронизации
│       ├── updater_badge.rs     # Бейдж доступности обновлений
│       └── window_controls.rs   # Платформенные кнопки окна (macOS / Windows Fluent)
├── features/                    # Изолированные бизнес-фичи
│   ├── chat_list/               # Боковая панель диалогов и контактов
│   │   ├── mod.rs               # Рендеринг вкладок чатов/контактов
│   │   ├── app_ext.rs           # Декомпозированная логика чат-листа
│   │   ├── chat_item.rs         # Строка диалога (64px)
│   │   ├── contact_item.rs      # Строка контакта (52px)
│   │   ├── header.rs            # Заголовок сайдбара и строка поиска
│   │   ├── nav_bar.rs           # Вкладки фильтрации
│   │   └── user_card.rs         # Карточка текущего профиля
│   ├── chat_room/               # Центральная панель беседы
│   │   ├── mod.rs               # Контейнер комнаты и координация
│   │   ├── app_ext.rs           # Бизнес-логика отправки, черновиков и истории
│   │   ├── composer.rs          # Поле ввода текста и панель вложений
│   │   ├── header.rs            # Заголовок чата, кнопки звонков и медиа
│   │   ├── message_item.rs      # Пузыри сообщений и статусы доставки
│   │   ├── room.rs              # Скроллер истории сообщений
│   │   └── empty_state.rs       # Заглушка при отсутствии сообщений
│   ├── calls/                   # Голосовые и видеозвонки
│   │   ├── mod.rs
│   │   ├── app_ext.rs           # Сигналинг звонков, медиапотоки
│   │   ├── call_page.rs         # Отдельная страница звонков
│   │   ├── indicator.rs         # Плавающий индикатор активного звонка
│   │   ├── shared_media_indicator.rs # Индикатор совместного прослушивания
│   │   └── window/              # Плавающее/полноэкранное окно звонка
│   │       ├── audio.rs         # Визуализаторы спектра и громкости
│   │       ├── video.rs         # Сетка видеопотоков пиров
│   │       ├── shared_media.rs  # Плеер синхронного аудио
│   │       └── helpers.rs
│   ├── inspector/               # Правая контекстная панель
│   │   ├── mod.rs
│   │   ├── app_ext.rs           # Логика инспектора
│   │   ├── peer_profile.rs      # Профиль собеседника
│   │   ├── group_info.rs        # Управление групповым чатом
│   │   └── shared_media.rs      # Галерея медиафайлов беседы
│   ├── settings/                # Страницы настроек (Аудио, Сеть, Тема, FFmpeg, Обновления)
│   ├── network/                 # Страница диагностики P2P и таблицы пиров
│   └── vault/                   # Хранилище локальных вложений и файлов
└── dialogs/                     # Модальные окна приложения
    ├── mod.rs
    ├── app_ext.rs               # Открытие/закрытие диалогов
    ├── add_contact.rs           # Добавление контакта по тикету
    ├── new_group.rs             # Создание группового чата
    ├── user_profile.rs          # Редактирование профиля
    ├── peer_profile.rs          # Модальный просмотр пира
    ├── group_info.rs            # Модальное окно участников группы
    ├── backup.rs                # Экспорт и импорт резервных копий
    ├── clear_data.rs            # Очистка локального хранилища и кэша
    ├── ffmpeg_filters.rs        # Настройка аудиофильтров FFmpeg
    ├── host.rs                  # DialogHost компонент
    └── modal_card.rs            # Карточка модального окна
```

---

## 5. Потоки данных и обработка событий

### Реактивная синхронизация с фоновым ядром (Event Router)

```mermaid
sequenceDiagram
    participant Core as glyph-core
    participant App as GlyphApp
    participant Slot as SlotNavigator (chat_room)
    participant List as chat_list Feature
    participant Call as calls Feature

    Core->>App: AppEvent::MessageReceived(msg)
    alt msg.chat_id == active_chat
        App->>Slot: ChatRoomIntent::AppendMessage(msg)
        Slot-->>Slot: Локальный рендер скроллера истории
    else msg.chat_id в LRU-кэше
        App->>Slot: ChatRoomIntent::AppendMessage(msg)
    else фоновый чат
        App->>List: ChatListIntent::IncrementUnread(msg.chat_id)
    end
    App->>List: ChatListIntent::UpdateLastPreview(msg)

    Core->>App: NetEvent::VideoFrameReceived(frame)
    App->>Call: call_model.update_frame(frame)
    Note over Call: Рендерится только видео-вьюпорт,<br/>shell и чат не затрагиваются!
```

---

## 6. Связь с реализацией

> Задачи, приоритеты и текущие статусы ведутся в [GitHub Projects — Glyph roadmap](https://github.com/orgs/glyph-platform/projects/3). Здесь сохранены технические требования; их описание не означает, что они реализованы или проверены.

Связанные карточки: [черновики и Composer](https://github.com/glyph-platform/glyph-messenger/issues/12), [виртуализация](https://github.com/glyph-platform/glyph-messenger/issues/21), [адресация звонков](https://github.com/glyph-platform/glyph-messenger/issues/11), [геометрия панелей](https://github.com/glyph-platform/glyph-messenger/issues/17), [масштаб и контраст](https://github.com/glyph-platform/glyph-messenger/issues/16), [доменные границы](https://github.com/glyph-platform/glyph-messenger/issues/24).
