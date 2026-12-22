use gpui_kit::component::kbd::Kbd;
use gpui_kit::*;

use crate::interface_scale::rem_px;

const NAME_SIZE: f32 = 14.0;
// The padding of the list and of a row, and the gap before the shortcut.
const AROUND_NAME: f32 = 8.0 + 16.0 + 8.0;
const FRAME_BORDERS: Pixels = px(2.0);
const CHECK_WIDTH: f32 = 16.0;
// Wider than any shortcut: a name that leaves this much free is not measured beside its own.
const SHORTCUT_ROOM: f32 = 160.0;

// gpui-component never shrinks the name of a command, so a long one pushes its shortcut out of
// the row. It is cut here because a row of our own would have all the rows of the palette
// measured again in each frame.
pub(super) struct NameCutter {
    wrapper: LineWrapperHandle,
    style: TextStyle,
    room: Pixels,
    search: FocusHandle,
}

impl NameCutter {
    pub(super) fn new(
        palette_width: f32,
        search: FocusHandle,
        window: &Window,
        cx: &App,
    ) -> NameCutter {
        let rem = window.rem_size();
        let style = window.text_style();
        NameCutter {
            wrapper: cx
                .text_system()
                .line_wrapper(style.font(), rem_px(NAME_SIZE).to_pixels(rem)),
            style,
            room: rem_px(palette_width - AROUND_NAME).to_pixels(rem) - FRAME_BORDERS,
            search,
        }
    }

    pub(super) fn cut(
        &mut self,
        name: &str,
        action: &dyn Action,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<SharedString> {
        let rem = window.rem_size();
        self.cut_to(name, self.room - rem_px(SHORTCUT_ROOM).to_pixels(rem))?;
        let shortcut = Kbd::binding_for_action_in(action, &self.search, window)
            .or_else(|| Kbd::binding_for_action(action, None, window));
        let beside = match shortcut {
            Some(shortcut) => {
                shortcut
                    .into_any_element()
                    .layout_as_root(AvailableSpace::min_size(), window, cx)
                    .width
            }
            None => rem_px(CHECK_WIDTH).to_pixels(rem),
        };
        self.cut_to(name, self.room - beside)
    }

    fn cut_to(&mut self, name: &str, width: Pixels) -> Option<SharedString> {
        let runs = [self.style.to_run(name.len())];
        let (shown, _) = self.wrapper.truncate_line(
            SharedString::from(name.to_string()),
            width,
            "…",
            &runs,
            TruncateFrom::End,
        );
        (shown != name).then_some(shown)
    }
}
