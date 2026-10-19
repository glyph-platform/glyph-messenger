# План внедрения анимаций в Glyph

> Документ-задание для ИИ-исполнителя. Здесь зафиксированы границы задачи,
> проверенные API, порядок работ и критерии приёмки. Код в рамках этого
> документа не менялся.
>
> Стек: Rust 2024, `gpui-kit 0.6.6` (`gpui-base` + `gpui-component`), GPUI.
> Ориентиры: паттерны движения shadcn/ui, перенесённые на нативные desktop-правила
> GPUI, и уже существующая motion-система `gpui-base`.

---

## 1. Резюме

В приложении сейчас почти нет собственных анимаций. При этом `gpui-component`
уже анимирует диалоги, sheet, popover, меню, tooltip, switch, checkbox, slider,
tab indicator, sidebar, spinner, skeleton, progress, notification и scrollbar.
Поэтому задача не в том, чтобы «добавить анимации везде», а в том, чтобы:

1. дать движение **кастомным поверхностям**, которые сейчас переключаются
   мгновенно;
2. использовать **семантические токены** `cx.theme().motion_tokens()`, а не
   случайные длительности;
3. сохранить desktop-поведение: короткие переходы, отсутствие bounce,
   уважение reduced motion, неизменные focus/Escape и отсутствие анимации,
   без которой нельзя понять состояние.

Рекомендуемый объём первой итерации:

- появление кастомных модальных окон (`OverlayNavigator`);
- смена активного чата;
- появление страницы/подстраницы настроек;
- смена вкладки сайдбара;
- появление чипа вложения в composer.

Вторая итерация, если нужен более «дорогой» полишинг:

- появление/скрытие баннера отключённого сервера через измеряемый reveal;
- появление контента инспектора;
- появление плашки звонка.

Явно **не входит** в первую итерацию:

- анимация ширины сайдбара и панели инспектора;
- анимация каждой строки сообщения;
- анимация hover-цветов, поиска, typing-индикатора и unread-бейджей;
- глобальный crossfade при смене темы;
- переписывание всех диалогов на `window.open_dialog`.

---

## 2. Что уже анимируется и что нельзя трогать

Перед изменениями нужно проверить фактическое поведение установленной версии,
а не полагаться на память. Пути ниже — внутри исходников crate в Cargo registry,
не в репозитории Glyph. В `gpui-component 0.6.6` уже есть движение в:

| Компонент | Где смотреть | Что уже делает |
|---|---|---|
| `Dialog` | `gpui-component/src/dialog/dialog.rs` | fade + slide, ~180 ms |
| `Sheet` | `gpui-component/src/sheet.rs` | slide, ~150 ms |
| `Popover` / `Dropdown` | `gpui-component/src/popover.rs` | enter ~150 ms |
| `Notification` | `gpui-component/src/notification.rs` | enter/exit |
| `Tab` / `TabBar` | `gpui-component/src/tab/tab.rs` | индикатор, ~200 ms |
| `Sidebar` | `gpui-component/src/sidebar/mod.rs` | width transition |
| `Switch`, `Checkbox`, `Slider` | соответствующие файлы | spring-анимации |
| `Spinner`, `Skeleton`, `Progress`, `Shimmer` | соответствующие файлы | бесконечные/циклические анимации |
| `Tooltip`, `Scrollbar` | соответствующие файлы | появление/затухание |

Правила:

- **Не оборачивать** `Dialog`, `Sheet`, `Popover`, `Notification`, `Spinner`,
  `Skeleton`, `Progress`, `Shimmer`, `Switch`, `Checkbox`, `Slider` в
  дополнительные enter-анимации. Это даст двойной fade и рассинхрон.
- Кастомные диалоги приложения (`AddContact`, `NewGroup`, профили, `GroupInfo`,
  `ConfirmDelete`) идут через `OverlayNavigator` и **не** используют
  `window.open_dialog`, поэтому их движение нужно добавить отдельно.
- Диалоги, открытые через `window.open_dialog` (`Backup`, `ClearData`,
  `FfmpegFilters`), уже получают motion от `gpui-component`; их не трогаем.
- `MessageScroller` уже владеет автоскроллом, jump-кнопкой и нижним fade.
  Не добавлять анимацию строк сообщений и не менять scroll-поведение.

---

## 3. Принципы движения (shadcn → desktop GPUI)

Из shadcn берём не CSS-классы, а правила:

1. **Motion объясняет изменение**, а не создаёт атмосферу. Нет анимации «просто
   так» и анимации на каждом компоненте.
2. **Коротко.** 120–180 ms для появления и микровзаимодействий, до 280 ms для
   крупных поверхностей. Никаких 500–800 ms.
3. **Маленькая дистанция.** 4 px для строк/панелей, 8 px для модальных карточек.
   Не двигать элемент через пол-экрана.
4. **Opacity + небольшой сдвиг** дают тот же эффект, что CSS `fade-in` +
   `slide-in-from-*`, но дешевле и не ломают layout.
5. **Не анимировать большой layout**, если opacity/inset передаёт отношение.
   Поэтому ширина resizable-панелей остаётся мгновенной.
6. **Enter — ease-out, exit — ease-in.** В `gpui-base` это
   `motion_tokens().easing_enter` и `easing_exit`.
7. **Прерываемость.** Если цель может измениться до завершения движения,
   использовать `transition`/`spring`, а не `with_animation`.
8. **Reduced motion обязателен.** Состояние должно читаться и без движения.
9. **Focus и клавиатура важнее картинки.** Анимация не должна перехватывать
   фокус, менять порядок Tab или требовать мышь.
10. **Не анимировать initial mount приложения**, если это выглядит как загрузка.
    Для чата и вкладок сайдбара используем presentation-generation, который
    стартует с 0 и увеличивается только при реальной смене.

---

## 4. Проверенный API и токены

### 4.1. Токены

Источник: `cx.theme().motion_tokens()` (трейт `gpui_kit::component::ActiveTheme`).
Дефолты `gpui-component 0.6.6`:

| Токен | Значение | Когда использовать |
|---|---|---|
| `duration_instant` | `0 ms` | отключённое движение, тесты |
| `duration_fast` | `120 ms` | fade строк, backdrop, chip, микровзаимодействия |
| `duration_normal` | `180 ms` | карточки диалогов, страницы, reveal баннера |
| `duration_slow` | `280 ms` | только крупные пространственные переходы, если понадобятся |
| `easing_enter` | `cubic-bezier(0.16, 1, 0.3, 1)` | появление |
| `easing_exit` | `cubic-bezier(0.4, 0, 1, 1)` | исчезновение |
| `easing_move` | `cubic-bezier(0.2, 0, 0, 1)` | перемещение/раскрытие |
| `spring_control` | 180 ms | контролы (уже используют компоненты) |
| `spring_move` | 280 ms, damping 0.85 | пространственные цели (уже используют компоненты) |
| `distance_short` | `0.25rem` = 4 px при 16 px | строки, chip, небольшие панели |
| `distance_medium` | `0.5rem` = 8 px при 16 px | модальные карточки |

Для пикселей использовать `tokens.distance_short.to_pixels(window.rem_size())`,
а не `px(4.)`, чтобы уважать масштаб интерфейса.

### 4.2. Какой API выбирать

| Задача | API | Важное ограничение |
|---|---|---|
| Одноразовое появление смонтированного элемента | `Animation::new(duration)` + `element.with_animation(id, animation, ...)` | ID стабилен между кадрами; новый ID перезапускает |
| Цель может измениться во время движения | `gpui_kit::base::transition(...)` | Нужны `&mut Window` и `&mut App`; ID — на каждое значение |
| Нужна физика/инерция/retarget | `gpui_kit::base::spring(...)` | Не использовать для pointer-drag без `with_travel(false)` |
| Элемент должен доиграть exit до unmount | `gpui_kit::base::Presence` | Рендерить, пока `sample.should_render()` |
| Раскрытие неизвестной высоты | `gpui_kit::base::MotionReveal` | Он только клипует; progress нужно передать |
| Каскад строк | `gpui_kit::base::Stagger` | По умолчанию не используем: списки сообщений не анимируем |
| Фиксированная последовательность | `Sequence` / `Keyframes` | В первой итерации не нужны |

Импорты:

```rust
use gpui_kit::component::ActiveTheme;
use gpui_kit::base::{
    Easing, MotionReveal, Presence, Spring, Stagger, Transition,
    spring, transition,
};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, ElementId, IntoElement,
    Pixels, Styled, Window, div, px,
};
```

`Easing` — не функция, а тип с методом `.sample(t)`. Для
`Animation::with_easing` нужно замыкание:

```rust
let easing = tokens.easing_enter.clone();
Animation::new(tokens.duration_normal).with_easing(move |t| easing.sample(t));
```

`with_animation` сам учитывает `reduce_motion`: одноразовая анимация
отрисовывается в конечном состоянии и не запрашивает кадры. `Presence`,
`transition`, `spring`, `Keyframes` и `Sequence` тоже переходят в конечное
состояние без кадров.

### 4.3. Чего в GPUI нет

Не выдумывать и не переносить по аналогии с CSS/React:

- у `Div` нет `.transition(...)`, `.animate_in(...)`, `.duration(...)`,
  `.ease(...)`, `.scale(...)` как CSS-свойств;
- нет `data-state="open"` и tailwind-классов `fade-in-0`, `zoom-in-95`,
  `slide-in-from-top-2`;
- нельзя анимировать произвольный `AnyElement` без `Styled`; оборачивайте в
  `div()`;
- `EffectTransition` из `gpui_kit::base::animation` — legacy-обёртка для
  фиксированных fade/slide/width/height. Для новых target-driven сценариев
  использовать `base::motion`, не `EffectTransition`;
- `MotionReveal` не анимирует сам себя; он принимает `progress: f32`;
- `transition` и `spring` требуют `Window` и `App`, поэтому в `render`
  используйте сигнатуру с `window: &mut Window`.

Перед написанием кода **сверить каждую сигнатуру с исходниками установленного
крейта** (см. раздел 10), а не с памятью или веб-примерами.

---

## 5. Архитектура motion-слоя

### 5.1. Один модуль, без «фреймворка анимаций»

Добавить `crates/glyph/src/app/motion.rs` и экспортировать его из
`crates/glyph/src/app/mod.rs`.

Модуль должен содержать только:

- тонкие helper-функции для повторяющегося enter-поведения;
- функцию построения `Animation` из токенов;
- unit-тесты чистых вычислений.

Он **не должен**:

- хранить глобальное состояние анимаций;
- знать про `AppState`, чаты, диалоги и бизнес-логику;
- запускать таймеры или `cx.spawn`;
- добавлять новые зависимости.

Предлагаемый контракт:

```rust
use std::time::Duration;

use gpui_kit::base::Easing;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, ElementId, IntoElement,
    Styled, Window, div,
};

fn animation(duration: Duration, easing: &Easing) -> Animation {
    let easing = easing.clone();
    Animation::new(duration).with_easing(move |t| easing.sample(t))
}

/// Быстрый fade для плотных списков, вкладок и небольших поверхностей.
pub(crate) fn enter_fade<E>(
    cx: &App,
    id: impl Into<ElementId>,
    element: E,
) -> AnyElement
where
    E: Styled + IntoElement + 'static,
{
    let tokens = cx.theme().motion_tokens();
    element
        .with_animation(
            id,
            animation(tokens.duration_fast, &tokens.easing_enter),
            |el, t| el.opacity(t),
        )
        .into_any_element()
}

/// Fade страницы/крупного блока: без сдвига, чтобы не клипать скролл.
pub(crate) fn enter_page<E>(
    cx: &App,
    id: impl Into<ElementId>,
    element: E,
) -> AnyElement
where
    E: Styled + IntoElement + 'static,
{
    let tokens = cx.theme().motion_tokens();
    element
        .with_animation(
            id,
            animation(tokens.duration_normal, &tokens.easing_enter),
            |el, t| el.opacity(t),
        )
        .into_any_element()
}

/// Появление с подъёмом на 4 px. Только для элементов, которым не страшен
/// paint-offset (chip, toast, карточка).
pub(crate) fn enter_rise<E>(
    window: &Window,
    cx: &App,
    id: impl Into<ElementId>,
    element: E,
) -> AnyElement
where
    E: Styled + IntoElement + 'static,
{
    let tokens = cx.theme().motion_tokens();
    let offset = tokens.distance_short.to_pixels(window.rem_size());
    element
        .with_animation(
            id,
            animation(tokens.duration_fast, &tokens.easing_enter),
            move |el, t| el.relative().top(offset * (1.0 - t)).opacity(t),
        )
        .into_any_element()
}
```

Если helper кажется лишним, допустимо писать `with_animation` на месте, но
нельзя дублировать магические числа и нельзя менять токены в разных файлах.

### 5.2. Стабильные ID

ID — часть контракта анимации. Правила:

- ID не зависит от индекса строки, `Vec`-позиции или текущего кадра.
- ID остаётся одинаковым при обычном `cx.notify()`, чтобы анимация не
  перезапускалась.
- ID меняется только когда действительно нужен новый проигрыш (новая
  активация чата, новая страница настроек, новая вкладка).
- Для уникальных сущностей использовать `Entity::entity_id()`; GPUI умеет
  `ElementId::from(("name", EntityId))`.
- Для generation-счётчиков использовать `(&'static str, u64)`.
- Backdrop модального слоя имеет **константный** ID, чтобы при открытии
  второго диалога поверх первого фон не мигал заново.

Рекомендуемые ID:

| Поверхность | ID |
|---|---|
| Backdrop модалок | `"overlay-backdrop"` |
| Карточка модалки | `("overlay-card", top_entity.entity_id())` |
| Чат | `("chat-enter", chat_activation_seq)` |
| Страница настроек | `("settings-enter", settings_nav_token)` |
| Вкладка сайдбара | `("sidebar-tab-enter", sidebar_tab_seq)` |
| Чип вложения | `SharedString::from(format!("attachment-enter-{}", path.display()))` |
| Инспектор | `("inspector-enter", top_entity.entity_id())` |
| Плашка звонка | `SharedString::from(format!("call-indicator-enter-{call_id:?}"))` |

### 5.3. Presentation-generation вместо магии в рендере

Чтобы не анимировать initial mount и не зависеть от случайных перерисовок,
добавить два счётчика в `AppState` (это presentation state, не бизнес-данные):

```rust
pub chat_activation_seq: u64,   // default 0
pub sidebar_tab_seq: u64,       // default 0
```

Правила:

- `chat_activation_seq` увеличивается **только** при реальной смене
  `state.active`. Все места, где сейчас пишется `state.active = Some(...)`,
  должны идти через один helper, чтобы не пропустить путь (создание чата,
  старт секретного чата, обычный `SelectChat`):

```rust
fn set_active_chat(state: &mut AppState, id: ChatId) {
    if state.active != Some(id) {
        state.active = Some(id);
        state.chat_activation_seq = state.chat_activation_seq.wrapping_add(1);
    }
}
```

- `sidebar_tab_seq` увеличивается в reducer при `Intent::SetSidebarTab`,
  если вкладка действительно изменилась:

```rust
Intent::SetSidebarTab(tab) => {
    if state.sidebar_tab != tab {
        state.sidebar_tab = tab;
        state.sidebar_tab_seq = state.sidebar_tab_seq.wrapping_add(1);
    }
}
```
- `settings_nav_token` уже существует и увеличивается при
  `OpenSettingsPage`; используем его.
- Счётчики не сохраняются на диск и не участвуют в бизнес-логике.
- При `seq == 0` обёртка анимации не применяется: первый рендер приложения
  не должен выглядеть как загрузка.

`SidebarState` получает копию `sidebar_tab_seq` через `sync_sidebar_state`,
чтобы рендер сайдбара не зависел от глобального состояния напрямую.

---

## 6. Пофайловый план

### 6.1. Кастомные модальные окна — `OverlayNavigator`

**Файлы:**

- `crates/gpui-mvi-nav/src/overlay.rs`
- `crates/gpui-mvi-nav/src/lib.rs`
- `crates/glyph/src/app/mod.rs`

**Проблема:** `render_overlay` сразу монтирует backdrop и карточку; открытие
выглядит как рывок. `window.open_dialog`-диалоги сюда не относятся.

**Решение:**

1. Добавить публичную конфигурацию:

```rust
#[derive(Clone)]
pub struct OverlayMotion {
    pub backdrop_duration: Duration,
    pub card_duration: Duration,
    pub easing: Easing,
    pub offset: Pixels,
}
```

2. Изменить сигнатуру:

```rust
pub fn render_overlay(
    &self,
    motion: Option<OverlayMotion>,
    on_dismiss_backdrop: Option<impl Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
) -> Option<AnyElement>
```

`None` сохраняет мгновенное поведение (полезно для тестов и других
потребителей).

3. Разделить слои. Сейчас backdrop — одновременно затемнение и flex-центрирование.
   Нужно:

```text
outer absolute inset_0 flex center (id = "modal-backdrop", on_click = dismiss)
├── dim layer: absolute inset_0, bg(rgba(0x00000080)), animate opacity
└── card: id = "modal-card-content", animate opacity + top
```

Так `opacity` затемнения не размывает карточку, а клик по фону продолжает
работать: клик по dim всплывает к родителю, карточка останавливает propagation.

4. Анимации:

- dim: `duration_fast`, `easing_enter`, `opacity(0..1)`;
- card: `duration_normal`, `easing_enter`, `opacity(0..1)` +
  `top(offset..0)` через `.relative()`;
- offset: `distance_medium` (8 px) из токенов приложения;
- backdrop ID — константа, card ID — `("overlay-card", entity_id())`.

В `overlay.rs` нужен локальный helper (не тянуть `app::motion` в navigator):

```rust
fn animation(duration: Duration, easing: &Easing) -> Animation {
    let easing = easing.clone();
    Animation::new(duration).with_easing(move |t| easing.sample(t))
}
```

Пример:

```rust
let backdrop_animation = animation(motion.backdrop_duration, &motion.easing);
let card_animation = animation(motion.card_duration, &motion.easing);
let offset = motion.offset;

let dim = div()
    .absolute()
    .inset_0()
    .bg(rgba(0x00000080))
    .with_animation("overlay-backdrop", backdrop_animation, |el, t| {
        el.opacity(t)
    })
    .into_any_element();

let card = div()
    .id("modal-card-content")
    .on_click(|_event, _window, cx| cx.stop_propagation())
    .child(top_entry.entity.clone())
    .with_animation(
        ("overlay-card", top_entry.entity.entity_id()),
        card_animation,
        move |el, t| el.relative().top(offset * (1.0 - t)).opacity(t),
    )
    .into_any_element();
```

5. В `GlyphApp::render` построить `OverlayMotion` один раз из токенов:

```rust
let overlay_motion = {
    let tokens = cx.theme().motion_tokens();
    gpui_mvi_nav::OverlayMotion {
        backdrop_duration: tokens.duration_fast,
        card_duration: tokens.duration_normal,
        easing: tokens.easing_enter.clone(),
        offset: tokens.distance_medium.to_pixels(window.rem_size()),
    }
};
```

и передать `Some(overlay_motion)`.

**Exit в этой итерации не делать.** Причина: `dismiss_top` удаляет
`NavEntry` синхронно, поэтому анимировать исчезновение нельзя без хранения
закрываемой сущности. Это отдельный рефакторинг с риском для focus и
hit-testing; см. раздел 8.

**Приёмка:**

- при открытии dim плавно появляется за 120 ms, карточка — за 180 ms;
- второй диалог поверх первого не перезапускает фон;
- после завершения opacity ровно 1, top ровно 0;
- Escape, клик по фону и restore focus работают как раньше;
- при reduced motion кадров не запрашивается;
- после закрытия не остаётся смонтированных узлов.

---

### 6.2. Смена активного чата

**Файлы:**

- `crates/glyph/src/app/components/chat/mod.rs`
- `crates/glyph/src/app/mvi/model.rs`
- `crates/glyph/src/app/mvi/reducer.rs`

**Проблема:** `SlotNavigator` подменяет сущность чата мгновенно.

**Решение:** обернуть активный чат в fade-переход, но **только** при реальной
активации.

```rust
let content = self.store.chat_slot.render_or_else(|| self.render_empty_state(cx));

if self.chat_activation_seq == 0 {
    return content;
}

motion::enter_fade(
    cx,
    ("chat-enter", self.chat_activation_seq),
    div().size_full().child(content),
)
```

Правила:

- fade only, 120 ms; сдвиг не нужен — чат большой, а `MessageScroller` не
  должен получить лишний paint-offset;
- не анимировать строки сообщений, скролл, typing-индикатор и unread;
- ID зависит только от `chat_activation_seq`;
- `activate_and_focus_in` остаётся без изменений: фокус уходит в composer;
- при возврате в кэшированный чат счётчик увеличивается снова, поэтому
  анимация повторяется.

**Приёмка:**

- переключение A → B даёт один короткий fade;
- повторный `cx.notify()` (новое сообщение, typing, presence) не перезапускает
  fade;
- возврат к A снова анимируется;
- scroll position и черновик сохраняются;
- первый чат при старте приложения не анимируется (`seq == 0`).

---

### 6.3. Страница и подстраницы настроек

**Файлы:**

- `crates/glyph/src/app/pages/settings/mod.rs`
- `crates/glyph/src/app/pages/settings/builder.rs`

**Проблема:** `Settings` пересоздаётся по `glyph-settings-{nav_token}`, но
переход между подстраницами выглядит мгновенным.

**Решение:** обернуть тело настроек в `enter_page` с ID
`("settings-enter", settings_nav_token)`.

```rust
let body = motion::enter_page(
    cx,
    ("settings-enter", self.settings_nav_token),
    div().id("settings-body-content").size_full().child(self::settings_ui(
        self.store.commands.clone(),
        self.settings_selected_page,
        self.settings_nav_token,
        cx,
    )),
);
```

Правила:

- только fade, без сдвига: тело — скроллируемая область, сдвиг может клипать
  верхний край и сбивать ощущение позиции;
- не анимировать высоту, не менять `settings_nav_token` искусственно;
- внешняя карточка/фон страницы не анимируется повторно;
- `Settings` уже сам пересоздаётся по токену; fade лишь маскирует remount.

**Приёмка:**

- открытие настроек и переход между подстраницами дают одинаковый короткий
  fade;
- скролл и выбранная подстраница не сбрасываются сверх существующего
  поведения;
- Escape и кнопка «К чатам» работают как раньше;
- reduced motion — без кадров.

---

### 6.4. Вкладки сайдбара (Chats / Contacts)

**Файлы:**

- `crates/glyph/src/app/components/sidebar/mod.rs`
- `crates/glyph/src/app/mvi/model.rs`
- `crates/glyph/src/app/mvi/reducer.rs`
- `crates/glyph/src/app/state.rs` (`sync_sidebar_state`)

**Проблема:** `list_content` переключается мгновенно.

**Решение:** обернуть список в `enter_fade` с ID
`("sidebar-tab-enter", self.state.sidebar_tab_seq)`.

```rust
let list_content = if self.state.sidebar_tab_seq == 0 {
    list_content
} else {
    motion::enter_fade(
        cx,
        ("sidebar-tab-enter", self.state.sidebar_tab_seq),
        div().size_full().child(list_content),
    )
};
```

Правила:

- только fade, 120 ms; список плотный, сдвиг и stagger не нужны;
- поиск и изменения unread/presence не меняют ID и не перезапускают анимацию;
- `sidebar_tab_seq` увеличивается в reducer `Intent::SetSidebarTab` только при
  реальной смене вкладки;
- не анимировать появление/исчезновение отдельных chat item.

**Приёмка:**

- переключение Chats ↔ Contacts даёт короткий fade;
- ввод в поиск не вызывает повторный fade;
- первый рендер приложения без анимации (`seq == 0`);
- клавиатурный фокус на поиске сохраняется.

---

### 6.5. Чип вложения в composer

**Файл:** `crates/glyph/src/app/components/chat/room.rs`

**Проблема:** при выборе файла чип появляется рывком и сдвигает composer.

**Решение:** обернуть чип в `enter_rise` с ID, зависящим от пути файла.

```rust
.when_some(self.state.pending_attachment.clone(), |this, path| {
    let chip = h_flex()
        // ... существующая разметка чипа ...
        ;
    let id = SharedString::from(format!("attachment-enter-{}", path.display()));

    this.child(motion::enter_rise(window, cx, id, chip))
})
```

Правила:

- 120 ms, 4 px; не анимировать высоту composer и не менять layout вручную;
- при замене файла ID меняется и анимация повторяется;
- удаление чипа остаётся мгновенным (exit не обязателен);
- `render_composer` получает `window: &mut Window`, если его там ещё нет.

**Приёмка:**

- выбор файла даёт короткое появление;
- удаление файла не оставляет пустого места;
- отправка сообщения с вложением не дёргает composer;
- reduced motion — без кадров.

---

### 6.6. Баннер отключённого сервера (вторая итерация)

**Файл:** `crates/glyph/src/app/components/chat/room.rs`

**Проблема:** баннер `show_server_banner` появляется/исчезает с изменением
высоты.

**Решение:** `Presence` + `MotionReveal`.

```rust
let tokens = cx.theme().motion_tokens();
let banner_presence = Presence::new("server-banner", show_server_banner)
    .transition(
        Transition::new(tokens.duration_normal)
            .easing(tokens.easing_enter.clone()),
    )
    .sample(window, cx);

let banner = banner_presence.should_render().then(|| {
    MotionReveal::new(
        "server-banner-reveal",
        banner_presence.progress,
        self.render_server_banner(cx),
    )
});
```

Правила:

- `Presence` держит баннер смонтированным до конца exit;
- `MotionReveal` измеряет натуральную высоту и клипует её по progress;
- контент баннера должен строиться независимо от `show_server_banner`, чтобы
  его можно было дорисовать на выходе;
- reduced motion: `Presence` сразу отдаёт Absent/Present, `MotionReveal`
  получает 0/1;
- не анимировать одновременно высоту и opacity большого списка.

**Приёмка:**

- баннер раскрывается/сворачивается без скачка;
- сообщения не дёргаются после завершения;
- при быстром reconnect → disconnect → reconnect анимация не застревает;
- reduced motion без кадров.

---

### 6.7. Контент инспектора (вторая итерация, опционально)

**Файлы:**

- `crates/glyph/src/app/state.rs` (`render_inspector`)
- `crates/glyph/src/app/components/layout/main_layout.rs`

**Проблема:** при push/pop инспектора контент меняется мгновенно, а ширина
панели меняется скачком.

**Решение:** анимировать **только контент**, не ширину панели.

```rust
let content = motion::enter_page(
    cx,
    ("inspector-enter", top_entity.entity_id()),
    div().size_full().child(self.store.inspector_stack.render_active()),
);
```

Правила:

- fade only, 180 ms;
- ширина `resizable_panel` не анимируется: `ResizablePanel::size` — это
  initial size, а не анимируемое значение; попытка анимировать ширину
  конфликтует с `ResizableState`;
- если нужен настоящий slide-over, это отдельный дизайн-рефакторинг с
  `Sheet`, а не анимация текущей панели;
- не анимировать заголовок и кнопку «Назад» вместе с контентом.

**Приёмка:**

- push/pop контента даёт мягкий fade;
- панель не «прыгает» во время анимации (она меняет ширину до/после, как и
  раньше);
- фокус после `pop_and_focus` остаётся корректным.

---

### 6.8. Плашка звонка (вторая итерация, опционально)

**Файл:** `crates/glyph/src/app/components/call/indicator.rs`

**Проблема:** плашка появляется мгновенно.

**Решение:** fade + 4 px rise, ID по `call_id`.

```rust
let Some(call_id) = self.call.call_id() else {
    return div().into_any_element();
};
let toast = h_flex()
    // ... существующая разметка ...
    ;
let id = SharedString::from(format!("call-indicator-enter-{call_id:?}"));

div()
    .absolute()
    .top(px(44.))
    .left_0()
    .right_0()
    .flex()
    .justify_center()
    .child(motion::enter_fade(cx, id, toast))
    .into_any_element()
```

Правила:

- только enter; exit не анимировать, потому что при `CallPhase::Idle` данные
  о собеседнике уже потеряны и плашка на выходе покажет неверный текст;
- ID по `call_id`, а не по фазе: переход Outgoing → Active не должен
  перезапускать анимацию;
- кнопки «Ответить»/«Завершить» остаются доступными сразу.

**Приёмка:**

- новый звонок даёт одно появление;
- смена фазы не перезапускает;
- завершение звонка убирает плашку без мигания;
- keyboard/focus не затронуты.

---

## 7. Явные non-goals и почему

| Что | Почему не делаем |
|---|---|
| Ширина сайдбара / инспектора | `ResizablePanel::size` задаёт initial size; анимация конфликтует с `ResizableState`. Это большой layout-change, противоречащий design guide. Если нужен slide — мигрировать на `gpui-component::Sidebar`/`Sheet`. |
| Строки сообщений | `MessageScroller` виртуализирован и следит за хвостом; per-row enter ломает измерения и scroll. |
| Hover-цвета кнопок/строк | Компоненты уже имеют state styles; плавный цвет требует ручного跟踪 hover и даёт мало пользы. |
| Поиск/typing/unread | Обновляются слишком часто; анимация каждого изменения читается как мерцание. |
| Тема приложения | Глобальный crossfade большой площади; тема должна меняться мгновенно и предсказуемо. |
| Spinner/Skeleton/Progress | Уже анимированы; повторная обёртка создаст двойное движение. |
| Открытие/закрытие окна | Управляется ОС; не входит в UI motion. |
| Exit кастомных модалок в v1 | Требует удержания закрываемой сущности, focus/hit-testing и таймера; делается отдельным этапом. |
| Анимация каждого компонента по умолчанию | Противоречит design guide: motion объясняет изменение, а не украшает. |

---

## 8. Опциональный этап: exit для кастомных модалок

Делать только после стабилизации enter-анимаций и только если продукт
действительно просит.

**Идея:**

1. `OverlayNavigator` получает `closing: Option<NavEntry<C, V>>`.
2. `dismiss_top` не удаляет запись, а переносит её в `closing`.
3. `render_overlay` рендерит текущий top и (если есть) `closing` поверх него.
4. Для `closing` использовать `Presence::new(("overlay-exit", entity_id), false)`
   с `Transition` на `duration_fast`/`easing_exit`.
5. Backdrop считать присутствующим, пока есть `entries`; при закрытии
   последнего — отдельный `Presence` для backdrop.
6. Focus восстанавливать сразу при dismiss, не ждать exit.
7. Закрывающуюся карточку сделать неинтерактивной: перекрыть hit-test shield
   или снять обработчики; иначе кнопки в уходящей карточке останутся активными
   на 120 ms.
8. После `PresenceSample::should_render() == false` удалить `closing`.
9. `render_overlay` должен получить `&mut Window`/`&mut App` или отдельный
   callback, чтобы сэмплировать `Presence`; не смешивать это с замыканием
   `cx.listener` без необходимости — возможно, потребуется вынести
   backdrop-dismiss в отдельный метод/экшен.

**Критерии:**

- exit не короче 120 ms и не длиннее 180 ms;
- повторное открытие во время exit не мигает;
- focus уже восстановлен, клавиатура не попадает в уходящую карточку;
- reduced motion удаляет мгновенно, без кадров;
- нет утечки `Entity`/`Subscription` после закрытия.

Если этот этап не нужен — явно оставить его за пределами задачи.

---

## 9. Тесты и проверка

### 9.1. Автоматические тесты

Добавить в `crates/glyph/Cargo.toml` и `crates/gpui-mvi-nav/Cargo.toml`:

```toml
[dev-dependencies]
gpui-kit = { version = "0.6", features = ["test-support"] }
```

Тесты должны проверять не пиксели, а контракты:

1. **Animation lifecycle**
   - после первого рендера анимируемого элемента
     `window.simulate_next_frame(cx)` возвращает > 0;
   - после `advance_clock(duration)` и следующего кадра — 0;
   - при `cx.set_reduce_motion(true)` кадров нет сразу.

2. **Overlay**
   - `present` монтирует top;
   - после завершения enter нет pending frames;
   - `present_and_focus_in` переводит фокус в дочерний view;
   - `dismiss_top_and_restore_focus` возвращает фокус;
   - Escape/backdrop-dismiss не сломаны.

3. **Motion helper**
   - `offset(0) == distance`, `offset(1) == 0`;
   - `enter_fade`/`enter_rise` не меняют тип/размер контента после завершения;
   - ID generation меняется только на реальном переходе.

4. **MVI-контракты**
   - `chat_activation_seq` увеличивается при смене active и не увеличивается
     при `AppendMessage`/`UpdateTyping`;
   - `sidebar_tab_seq` увеличивается только при смене вкладки.

5. **Reduced motion**
   - как минимум один UI-тест с `cx.set_reduce_motion(true)` для overlay;
   - проверка, что после завершения анимации нет pending frames.

Пример скелета UI-теста (адаптировать под фактический API `TestAppContext`):

```rust
#[gpui_kit::test]
fn overlay_enter_requests_frames_then_settles(cx: &mut TestAppContext) {
    // открыть harness-окно, вызвать present, отрисовать
    // assert pending > 0
    // advance_clock(duration), отрисовать
    // assert pending == 0
}
```

Команды:

```sh
cargo fmt --all -- --check
cargo clippy -p glyph -p gpui-mvi-nav --all-targets -- -D warnings
cargo test -p glyph -p gpui-mvi-nav
```

### 9.2. Ручная проверка

Проверить в реальном окне, не только в тестах:

- Windows (основная платформа), при возможности macOS/Linux;
- светлая и тёмная темы;
- масштаб шрифта 14 / 16 / 20;
- reduced motion включён и выключен;
- 60 Hz и 120 Hz, если доступно;
- клавиатура: открыть/закрыть диалог, переключить чат, открыть настройки,
  переключить вкладку сайдбара, ответить на звонок;
- быстрое многократное переключение чатов и вкладок;
- открытие второго диалога поверх первого;
- resize окна во время анимации;
- scroll position и черновик после смены чата;
- отсутствие «залипания» на opacity 0.99 или смещения 1 px;
- отсутствие анимации при старте приложения.

---

## 10. Порядок работ для ИИ-исполнителя

Работать маленькими PR, не смешивать рефакторинг и анимации.

### PR 1 — база

- Создать `crates/glyph/src/app/motion.rs`, экспортировать из `app/mod.rs`.
- Добавить `enter_fade`, `enter_page`, `enter_rise`, `animation`.
- Добавить `chat_activation_seq` и `sidebar_tab_seq` в `AppState`;
  централизовать изменение `active`; обновить `sync_sidebar_state`.
- Добавить dev-dependency `test-support`.
- Unit-тесты на helpers и счётчики.
- Ничего визуально не менять.

### PR 2 — модалки

- `OverlayMotion` + `render_overlay` с двумя слоями.
- Подключить в `GlyphApp::render` из токенов.
- Тесты overlay + reduced motion.
- Ручная проверка стека диалогов.

### PR 3 — основные enter-переходы

- Чат (`chat/mod.rs`).
- Настройки (`settings/mod.rs`).
- Вкладка сайдбара (`sidebar/mod.rs`).
- Чип вложения (`chat/room.rs`, при необходимости добавить `window` в
  `render_composer`).
- По одному тесту/ручной проверке на поверхность.

### PR 4 — presence/reveal (если нужно)

- Баннер сервера: `Presence` + `MotionReveal`.
- Контент инспектора: fade по `top_entity.entity_id()`.
- Плашка звонка: enter по `call_id`.
- Проверить, что exit-контент не остаётся интерактивным.

### PR 5 — финальный аудит

- Пройти по списку «что уже анимируется» и убедиться, что нет двойных
  анимаций.
- Проверить `rg` по `Duration::from_millis`, `Animation::new`, `with_animation`,
  `Presence`, `transition`, `spring`: не осталось магических чисел и
  одноразовых ID.
- Прогнать `cargo fmt`, `clippy`, `test`.
- Записать короткие видео/gif для каждого изменённого перехода.
- Заполнить таблицу «поверхность → ID → API → reduced motion → тест».

---

## 11. Правила для ИИ, который будет реализовывать

1. Сначала прочитать:
   - этот документ;
   - `docs/UI_ARCHITECTURE.md`;
   - `https://gpui-kit.com/docs/animation.md`;
   - `https://gpui-kit.com/base/motion.md`;
   - исходники `gpui-kit 0.6.6` / `gpui-base 0.6.6` в Cargo registry.
2. Не выдумывать API. Если метода нет в исходниках установленной версии —
   остановиться и найти правильный способ.
3. Не добавлять новые зависимости. Всё уже есть в `gpui-kit` и `gpui-base`.
4. Не менять бизнес-логику и MVI-контракты ради анимации. Счётчики
   generation — единственное допустимое presentation-состояние.
5. Не добавлять анимацию в `render_message_row`, `MessageScroller`,
   `Scrollbar`, `Spinner`, `Skeleton`, `Progress`, `Shimmer`.
6. Не использовать индексы списков в ID. Только доменные ID или generation.
7. Не вызывать `cx.notify()`, `window.refresh()` или
   `window.request_animation_frame()` из анимационного замыкания.
8. Не захватывать в замыкание большие `Vec`/`Rc`; только `Copy`-значения
   (offset, duration, easing).
9. Не анимировать width/height resizable-панелей. Для reveal использовать
   `MotionReveal` только на небольших баннерах.
10. Не делать exit-анимацию, которая оставляет кликабельные кнопки в уходящей
    карточке. Если делаете exit — добавьте hit-test shield и restore focus.
11. Проверять reduced motion до и после: `cx.set_reduce_motion(true)` не
    должен оставлять pending frames.
12. Каждый PR должен быть самостоятельным и откатываемым. Если анимация
    ухудшает читаемость или вызывает layout shift — убрать её, а не
    «подкручивать» тайминги.

---

## 12. Definition of Done

- [ ] Все новые длительности/дистанции взяты из `motion_tokens()`.
- [ ] Нет магических `Duration::from_millis(...)` вне `motion.rs`/тестов.
- [ ] У каждой анимации есть стабильный ID и объяснение, когда он меняется.
- [ ] Нет анимации на initial mount приложения (чат/сайдбар).
- [ ] Нет анимации строк сообщений, скролла, поиска, typing, unread.
- [ ] Нет двойной анимации на `gpui-component`-компонентах.
- [ ] Reduced motion: все переходы мгновенные, pending frames = 0.
- [ ] Focus/Escape/Tab не изменились; restore focus работает.
- [ ] После завершения анимации элемент стоит ровно в конечной геометрии.
- [ ] Нет layout shift после завершения.
- [ ] `cargo fmt --check`, `clippy -D warnings`, `test` проходят.
- [ ] Ручная проверка на Windows в light/dark, 14/16/20 px, reduced motion
      on/off.
- [ ] Есть короткие видео/gif каждого перехода для ревью.

---

## 13. Краткая шпаргалка

```text
Появление строки/панели      → enter_fade (120 ms)
Появление страницы/настроек  → enter_page (180 ms, fade only)
Появление chip/плашки        → enter_rise (120 ms, 4 px)
Модальная карточка           → opacity + top 8 px, 180 ms
Backdrop                     → opacity, 120 ms, постоянный ID
Смена чата                   → fade 120 ms по chat_activation_seq
Смена вкладки сайдбара       → fade 120 ms по sidebar_tab_seq
Баннер с изменением высоты   → Presence + MotionReveal, 180 ms
Exit модалки                 → отдельный этап, не в v1
Ширина resizable-панели      → не анимировать
Строки сообщений             → не анимировать
```

Если сомневаешься — выбирай меньший эффект, меньшую дистанцию и более
короткую длительность. В desktop-интерфейсе качество движения — это
отсутствие лишнего движения.
