# R65 adaptive compact desktop settings

An actual 800×500 Windows window at 125% application scale previously used two rows of category navigation and fixed-height visual cards. Accessibility bounds showed the first appearance cards ended 108 physical pixels below the fixed Save button's top, so the initial cards were mostly clipped by the settings scrolling viewport.

The compact navigation now uses the available dialog body height rather than the outer window height. On short windows it presents all four categories in one row with uniform short or full captions (the full accessible labels remain). The current section and Find Settings stay visible. Brief page descriptions move to the title tooltip only when space is short, and appearance/layout cards retain a scaled visual preview with independent room for their captions. Full-size visual cards, labels and longer explanations remain for normal-height dialogs.

No setting, search target, persistence rule, engine selection, workspace layout value, or fixed Save/Restore action was removed. Offscreen regression tests at 512×320 and 512×288 logical pixels verify single-row navigation, a fully visible first appearance choice without scrolling, and a separate footer. The 16 settings tests also exercise existing high-DPI layouts, accesskit search, shortcuts, reset, and independent appearance/layout state.
