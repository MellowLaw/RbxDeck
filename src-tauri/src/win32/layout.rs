use std::mem::size_of;

use ::windows::{
    Win32::{
        Foundation::{LPARAM, RECT},
        Graphics::Gdi::{
            EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
        },
        UI::WindowsAndMessaging::MONITORINFOF_PRIMARY,
    },
    core::BOOL,
};
use serde::{Deserialize, Serialize};

use crate::error::{AppError, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LayoutMode {
    #[default]
    Grid,
    Cascade,
    Micro,
    MicroLarge,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WindowSize {
    #[default]
    Default,
    Normal,
    Small,
}

const GAP: i32 = 4;
const MICRO: (i32, i32) = (320, 240);

pub(crate) struct Monitor {
    pub id: String,
    pub primary: bool,
    pub work: Rect,
}

unsafe extern "system" fn collect_monitor(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    context: LPARAM,
) -> BOOL {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: MONITORINFOEXW begins with MONITORINFO and advertises the extended size.
    if unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo as *mut MONITORINFO) }.as_bool() {
        let end = info
            .szDevice
            .iter()
            .position(|char| *char == 0)
            .unwrap_or(info.szDevice.len());
        let bounds = info.monitorInfo.rcWork;
        // SAFETY: EnumDisplayMonitors supplies the caller's live vector synchronously.
        let monitors = unsafe { &mut *(context.0 as *mut Vec<Monitor>) };
        monitors.push(Monitor {
            id: String::from_utf16_lossy(&info.szDevice[..end]),
            primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            work: Rect {
                x: bounds.left,
                y: bounds.top,
                width: bounds.right.saturating_sub(bounds.left),
                height: bounds.bottom.saturating_sub(bounds.top),
            },
        });
    }
    BOOL(1)
}

pub(crate) fn monitors() -> Result<Vec<Monitor>> {
    let mut monitors = Vec::<Monitor>::new();
    // SAFETY: Output is collected into this exclusively borrowed vector during enumeration.
    let ok = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect_monitor),
            LPARAM((&mut monitors as *mut Vec<Monitor>) as isize),
        )
    };
    if !ok.as_bool() || monitors.is_empty() {
        return Err(AppError::MonitorMissing);
    }
    monitors.sort_by_key(|monitor| (!monitor.primary, monitor.work.x, monitor.work.y));
    Ok(monitors)
}

pub(crate) fn slots(work: Rect, count: usize, mode: LayoutMode) -> Result<Vec<Rect>> {
    if count == 0 {
        return Ok(Vec::new());
    }
    if matches!(mode, LayoutMode::Cascade) {
        let width = ((work.width * 48) / 100).clamp(380, 1100).min((work.width - GAP * 2).max(320));
        let height = ((work.height * 56) / 100).clamp(280, 760).min((work.height - GAP * 2).max(240));
        let step_x = 38;
        let step_y = 34;
        let max_steps_x = ((work.width - width - GAP * 2).max(0) / step_x).max(1) as usize;
        let max_steps_y = ((work.height - height - GAP * 2).max(0) / step_y).max(1) as usize;
        let cycle = max_steps_x.min(max_steps_y).max(1);
        return Ok((0..count)
            .map(|index| {
                let step = (index % cycle) as i32;
                Rect {
                    x: work.x + GAP + step * step_x,
                    y: work.y + GAP + step * step_y,
                    width,
                    height,
                }
            })
            .collect());
    }
    let (columns, width, height) = match mode {
        LayoutMode::Cascade => unreachable!(),
        LayoutMode::Micro | LayoutMode::MicroLarge => {
            let (width, height) = if matches!(mode, LayoutMode::MicroLarge) {
                (400, 300)
            } else {
                MICRO
            };
            let columns = (work.width - GAP).max(0) / (width + GAP);
            let rows = (work.height - GAP).max(0) / (height + GAP);
            let capacity = columns as usize * rows as usize;
            if count > capacity {
                return Err(AppError::LayoutCapacity { capacity });
            }
            (columns, width, height)
        }
        LayoutMode::Grid => {
            let ultrawide = work.width * 10 > work.height * 20;
            let preferred = match count {
                1 => 1,
                2..=4 => if ultrawide && count >= 3 { count } else { 2 },
                5..=6 => if ultrawide { 4 } else { 3 },
                _ => if ultrawide { 5 } else { 4 },
            };
            let max_columns = ((work.width - GAP).max(0) / (MICRO.0 + GAP)).min(6) as usize;
            let max_rows = ((work.height - GAP).max(0) / (MICRO.1 + GAP)) as usize;
            let capacity = max_columns * max_rows;
            if count > capacity {
                return Err(AppError::LayoutCapacity { capacity });
            }
            let columns = preferred.clamp(count.div_ceil(max_rows), max_columns);
            let rows = count.div_ceil(columns) as i32;
            let columns = columns as i32;
            let width = (work.width - GAP) / columns - GAP;
            let height = (work.height - GAP) / rows - GAP;
            (columns, width, height)
        }
    };
    Ok((0..count)
        .map(|index| {
            let index = index as i32;
            Rect {
                x: work.x + GAP + (index % columns) * (width + GAP),
                y: work.y + GAP + (index / columns) * (height + GAP),
                width,
                height,
            }
        })
        .collect())
}

pub(crate) fn window_slots(
    work: Rect,
    mode: LayoutMode,
    sizes: &[WindowSize],
) -> Result<Vec<Rect>> {
    if sizes.iter().all(|size| matches!(size, WindowSize::Default)) {
        return slots(work, sizes.len(), mode);
    }

    let default_size = match mode {
        LayoutMode::Grid | LayoutMode::Cascade => None,
        LayoutMode::Micro => Some(MICRO),
        LayoutMode::MicroLarge => Some((400, 300)),
    };
    let dimensions: Vec<_> = sizes
        .iter()
        .map(|size| match size {
            WindowSize::Default => default_size,
            WindowSize::Normal => None,
            WindowSize::Small => Some((240, 180)),
        })
        .collect();
    let fixed_count = dimensions.iter().flatten().count();
    let normal_count = sizes.len() - fixed_count;
    let Some((cell_width, cell_height)) = dimensions.iter().flatten().copied().max() else {
        return slots(work, normal_count, LayoutMode::Grid);
    };
    let step_x = cell_width + GAP;
    let step_y = cell_height + GAP;
    let columns = ((work.width - GAP).max(0) / step_x) as usize;
    let rows = ((work.height - GAP).max(0) / step_y) as usize;
    if fixed_count > columns * rows {
        return Err(AppError::MixedLayoutCapacity);
    }

    let (normal, fixed_x, fixed_y, fixed_columns) = if normal_count == 0 {
        (Vec::new(), work.x, work.y, columns)
    } else {
        // Keep the normal grid together. Prefer a strip at the right, then try below it.
        let right_columns = fixed_count.div_ceil(rows);
        let right_width = right_columns as i32 * step_x;
        let normal_left = Rect {
            width: work.width - right_width,
            ..work
        };
        if let Ok(normal) = slots(normal_left, normal_count, LayoutMode::Grid) {
            (normal, work.x + normal_left.width, work.y, right_columns)
        } else {
            let bottom_height = fixed_count.div_ceil(columns) as i32 * step_y;
            let normal_top = Rect {
                height: work.height - bottom_height,
                ..work
            };
            let normal = slots(normal_top, normal_count, LayoutMode::Grid)
                .map_err(|_| AppError::MixedLayoutCapacity)?;
            (normal, work.x, work.y + normal_top.height, columns)
        }
    };

    let mut normal = normal.into_iter();
    let mut fixed_index = 0;
    Ok(dimensions
        .into_iter()
        .map(|size| {
            if let Some((width, height)) = size {
                let cell = Rect {
                    x: fixed_x + GAP + (fixed_index % fixed_columns) as i32 * step_x,
                    y: fixed_y + GAP + (fixed_index / fixed_columns) as i32 * step_y,
                    width,
                    height,
                };
                fixed_index += 1;
                cell
            } else {
                normal.next().expect("one grid slot per normal window")
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_grid_preserves_monitor_origin_and_work_area() {
        let work = Rect {
            x: -1920,
            y: 40,
            width: 1920,
            height: 1040,
        };
        for (count, columns) in [(4, 2), (6, 3), (8, 4)] {
            let slots = slots(work, count, LayoutMode::Grid).unwrap();
            assert_eq!(slots.len(), count);
            assert_eq!((slots[0].x, slots[0].y), (-1916, 44));
            assert_eq!(slots[columns].x, slots[0].x);
            assert!(slots[columns].y > slots[0].y);
            assert!(
                slots
                    .iter()
                    .all(|slot| slot.x + slot.width < work.x + work.width
                        && slot.y + slot.height < work.y + work.height)
            );
        }
    }

    #[test]
    fn micro_grid_uses_fixed_dimensions_and_rejects_overflow() {
        let work = Rect {
            x: 0,
            y: 0,
            width: 1024,
            height: 768,
        };
        let placed = slots(work, 9, LayoutMode::Micro).unwrap();
        assert_eq!(
            placed[8],
            Rect {
                x: 652,
                y: 492,
                width: 320,
                height: 240
            }
        );
        assert!(matches!(
            slots(work, 10, LayoutMode::Micro),
            Err(AppError::LayoutCapacity { capacity: 9 })
        ));
        let roomy = slots(work, 4, LayoutMode::MicroLarge).unwrap();
        assert_eq!(
            (roomy[3].x, roomy[3].y, roomy[3].width, roomy[3].height),
            (408, 308, 400, 300)
        );
        assert!(matches!(
            slots(work, 5, LayoutMode::MicroLarge),
            Err(AppError::LayoutCapacity { capacity: 4 })
        ));
        assert!(slots(work, 0, LayoutMode::Grid).unwrap().is_empty());
    }

    #[test]
    fn mixed_sizes_stay_in_order_and_inside_the_work_area() {
        let work = Rect {
            x: -1280,
            y: 20,
            width: 1280,
            height: 760,
        };
        let placed = window_slots(
            work,
            LayoutMode::Grid,
            &[
                WindowSize::Small,
                WindowSize::Normal,
                WindowSize::Default,
                WindowSize::Small,
            ],
        )
        .unwrap();
        for small in [placed[0], placed[3]] {
            assert_eq!((small.width, small.height), (240, 180));
            assert!(small.x >= placed[2].x + placed[2].width);
        }
        assert_eq!(placed[3].y, placed[0].y + 180 + GAP);
        assert!(placed[1].width > 240 && placed[2].width > 240);
        assert!(placed.into_iter().all(|slot| slot.x >= work.x
            && slot.y >= work.y
            && slot.x + slot.width <= work.x + work.width
            && slot.y + slot.height <= work.y + work.height));
    }

    #[test]
    fn mixed_sizes_fall_back_to_a_bottom_strip_or_report_no_fit() {
        let work = Rect {
            x: 0,
            y: 0,
            width: 514,
            height: 800,
        };
        let sizes = [WindowSize::Normal, WindowSize::Default, WindowSize::Small];
        let placed = window_slots(work, LayoutMode::Micro, &sizes).unwrap();
        assert_eq!((placed[1].width, placed[1].height), MICRO);
        assert_eq!((placed[2].width, placed[2].height), (240, 180));
        assert!(placed[1].y > placed[0].y + placed[0].height);
        assert!(placed[2].y > placed[1].y + placed[1].height);
        assert!(matches!(
            window_slots(
                Rect {
                    height: 450,
                    ..work
                },
                LayoutMode::Micro,
                &sizes
            ),
            Err(AppError::MixedLayoutCapacity)
        ));
    }
}
