use gpui_kit::*;

use super::Workspace;
use super::text_columns_choices::ColumnMove;
use super::text_columns_combo::ListMove;
use super::text_columns_model::Kind;
use crate::actions::*;
use zenkai_engine::ColumnFormat;

impl Workspace {
    pub(super) fn with_text_columns_actions<E: InteractiveElement>(
        root: E,
        cx: &mut Context<Self>,
    ) -> E {
        root.on_action(
            cx.listener(|this, _: &TextToColumns, window, cx| {
                this.open_text_to_columns(window, cx)
            }),
        )
        .on_action(cx.listener(|this, _: &CloseTextToColumns, window, cx| {
            this.close_text_columns(window, cx)
        }))
        .on_action(cx.listener(|this, _: &CancelTextToColumns, window, cx| {
            this.cancel_text_to_columns(window, cx)
        }))
        .on_action(cx.listener(|this, _: &ConfirmTextToColumns, window, cx| {
            this.confirm_text_to_columns(window, cx)
        }))
        .on_action(
            cx.listener(|this, _: &TextToColumnsNext, window, cx| this.text_next(window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &TextToColumnsBack, window, cx| this.text_back(window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &TextToColumnsFinish, window, cx| this.text_finish(window, cx)),
        )
        .on_action(cx.listener(|this, _: &TextToColumnsAdvanced, window, cx| {
            this.set_text_advanced(true, window, cx)
        }))
        .on_action(
            cx.listener(|this, _: &TextToColumnsAdvancedOk, window, cx| {
                this.apply_text_advanced(window, cx)
            }),
        )
        .on_action(cx.listener(|this, _: &TextToColumnsDelimited, window, cx| {
            this.text_set_kind(Kind::Delimited, window, cx)
        }))
        .on_action(cx.listener(|this, _: &TextToColumnsFixed, window, cx| {
            this.text_set_kind(Kind::FixedWidth, window, cx)
        }))
        .on_action(cx.listener(|this, _: &TextToColumnsTab, _, cx| {
            this.text_toggle_delimiter(zenkai_engine::Delimiter::Tab, cx)
        }))
        .on_action(cx.listener(|this, _: &TextToColumnsSemicolon, _, cx| {
            this.text_toggle_delimiter(zenkai_engine::Delimiter::Semicolon, cx)
        }))
        .on_action(cx.listener(|this, _: &TextToColumnsComma, _, cx| {
            this.text_toggle_delimiter(zenkai_engine::Delimiter::Comma, cx)
        }))
        .on_action(cx.listener(|this, _: &TextToColumnsSpace, _, cx| {
            this.text_toggle_delimiter(zenkai_engine::Delimiter::Space, cx)
        }))
        .on_action(cx.listener(|this, _: &TextToColumnsOther, window, cx| {
            this.text_toggle_other(window, cx)
        }))
        .on_action(
            cx.listener(|this, _: &TextToColumnsConsecutive, _, cx| {
                this.text_toggle_consecutive(cx)
            }),
        )
        .on_action(cx.listener(|this, _: &TextToColumnsFormatGeneral, _, cx| {
            this.text_set_format(ColumnFormat::General, cx)
        }))
        .on_action(cx.listener(|this, _: &TextToColumnsFormatText, _, cx| {
            this.text_set_format(ColumnFormat::Text, cx)
        }))
        .on_action(cx.listener(|this, _: &TextToColumnsFormatDate, _, cx| {
            this.text_set_format(ColumnFormat::Date(this.text_date_order()), cx)
        }))
        .on_action(cx.listener(|this, _: &TextToColumnsFormatSkip, _, cx| {
            this.text_set_format(ColumnFormat::Skip, cx)
        }))
        .on_action(
            cx.listener(|this, _: &TextToColumnsRulerLeft, _, cx| this.text_ruler_move(-1, cx)),
        )
        .on_action(
            cx.listener(|this, _: &TextToColumnsRulerRight, _, cx| this.text_ruler_move(1, cx)),
        )
        .on_action(cx.listener(|this, _: &TextToColumnsRulerAdd, _, cx| this.text_ruler_insert(cx)))
        .on_action(
            cx.listener(|this, _: &TextToColumnsRulerRemove, _, cx| this.text_ruler_remove(cx)),
        )
        .on_action(
            cx.listener(|this, _: &TextToColumnsPrevColumn, window, cx| {
                this.text_move_column(ColumnMove::Previous, window, cx)
            }),
        )
        .on_action(
            cx.listener(|this, _: &TextToColumnsNextColumn, window, cx| {
                this.text_move_column(ColumnMove::Next, window, cx)
            }),
        )
        .on_action(
            cx.listener(|this, _: &TextToColumnsFirstColumn, window, cx| {
                this.text_move_column(ColumnMove::First, window, cx)
            }),
        )
        .on_action(
            cx.listener(|this, _: &TextToColumnsLastColumn, window, cx| {
                this.text_move_column(ColumnMove::Last, window, cx)
            }),
        )
        .on_action(
            cx.listener(|this, _: &TextToColumnsRowsUp, _, cx| this.text_scroll_rows(-1.0, cx)),
        )
        .on_action(
            cx.listener(|this, _: &TextToColumnsRowsDown, _, cx| this.text_scroll_rows(1.0, cx)),
        )
        .on_action(cx.listener(|this, _: &TextToColumnsOpenList, window, cx| {
            this.open_text_list(window, cx)
        }))
        .on_action(cx.listener(|this, _: &TextToColumnsCloseList, _, cx| this.close_text_list(cx)))
        .on_action(
            cx.listener(|this, _: &TextToColumnsListUp, _, cx| {
                this.move_text_list(ListMove::Up, cx)
            }),
        )
        .on_action(cx.listener(|this, _: &TextToColumnsListDown, _, cx| {
            this.move_text_list(ListMove::Down, cx)
        }))
        .on_action(cx.listener(|this, _: &TextToColumnsListFirst, _, cx| {
            this.move_text_list(ListMove::First, cx)
        }))
        .on_action(cx.listener(|this, _: &TextToColumnsListLast, _, cx| {
            this.move_text_list(ListMove::Last, cx)
        }))
        .on_action(
            cx.listener(|this, _: &TextToColumnsPickListItem, window, cx| {
                this.pick_text_list_highlighted(window, cx)
            }),
        )
        .on_action(
            cx.listener(|this, _: &TextToColumnsTrailing, _, cx| this.text_toggle_trailing(cx)),
        )
        .on_action(
            cx.listener(|this, _: &TextToColumnsDefault, window, cx| this.text_default(window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &TextToColumnsFocusPrevious, window, cx| {
                this.text_focus_delimiter(-1, window, cx)
            }),
        )
        .on_action(cx.listener(|this, _: &TextToColumnsFocusNext, window, cx| {
            this.text_focus_delimiter(1, window, cx)
        }))
        .on_action(
            cx.listener(|this, _: &TextToColumnsRulerShiftLeft, _, cx| {
                this.text_ruler_shift(-1, cx)
            }),
        )
        .on_action(
            cx.listener(|this, _: &TextToColumnsRulerShiftRight, _, cx| {
                this.text_ruler_shift(1, cx)
            }),
        )
    }
}
