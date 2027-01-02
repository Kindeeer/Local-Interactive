//! Experimental native markers for the murals layer, toggled with Ctrl+F10.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::abi::Text;

const ADD_FOR_COORDS: u64 = 0x0969_2FFD_AAB2_62AC;
const REMOVE: u64 = 0xB855_5AB5_0D3C_3625;
const EXISTS: u64 = 0xBF7F_4C4E_327D_05E8;
const GET_COORDS: u64 = 0x6842_59FC_DFE3_CE68;
const WAYPOINT_STYLE: u64 = 0x85C4_987B;
const CHECK_EVERY: Duration = Duration::from_millis(500);

struct Marker {
    handle: i32,
    position: [f32; 3],
}

struct Pilot {
    enabled: bool,
    owner: usize,
    checked: Option<Instant>,
    markers: BTreeMap<usize, Marker>,
}

static REQUESTED: AtomicBool = AtomicBool::new(false);
static PILOT: Mutex<Pilot> = Mutex::new(Pilot {
    enabled: true,
    owner: 0,
    checked: None,
    markers: BTreeMap::new(),
});
static ACTIVE: Mutex<Vec<(usize, [f32; 3])>> = Mutex::new(Vec::new());

pub fn request() {
    REQUESTED.store(true, Ordering::Release);
}

pub fn active_places() -> Vec<(usize, [f32; 3])> {
    ACTIVE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

pub fn tick(player_ready: bool) {
    let toggled = REQUESTED.swap(false, Ordering::AcqRel);
    let mut pilot = PILOT.lock().unwrap_or_else(PoisonError::into_inner);
    if !toggled && !pilot.enabled && pilot.markers.is_empty() {
        return;
    }
    if !toggled
        && pilot
            .checked
            .is_some_and(|last| last.elapsed() < CHECK_EVERY)
    {
        return;
    }
    let Some(host) = crate::game::host() else {
        return;
    };
    let (Some(exists), Some(invoke), Some(script_thread)) = (
        host.natives.exists,
        host.natives.invoke,
        host.natives.script_thread,
    ) else {
        if toggled {
            report("API de marcadores nativos indisponível.");
        }
        return;
    };
    let owner = script_thread();
    if owner == 0
        || ![ADD_FOR_COORDS, REMOVE, EXISTS, GET_COORDS]
            .into_iter()
            .all(|hash| exists(hash))
    {
        if toggled {
            report("Funções de mapa indisponíveis nesta sessão.");
        }
        return;
    }
    pilot.checked = Some(Instant::now());

    if toggled {
        pilot.enabled = !pilot.enabled;
    }
    if !pilot.markers.is_empty() && pilot.owner != owner {
        // Blips belong to the game script that created them. Another script's
        // existence query can return false for a marker that is still there.
        if toggled {
            report("A alteração aguarda a thread que criou os marcadores.");
        }
        return;
    }
    pilot.owner = owner;

    let wanted: BTreeMap<_, _> = if pilot.enabled && player_ready {
        larp_achievements::native_map_points("murals")
            .into_iter()
            .collect()
    } else {
        BTreeMap::new()
    };
    let invoke = |hash, args: &[u64], result: &mut [u64]| {
        // SAFETY: the script thread was checked above. These slices and any
        // referenced values stay alive through the synchronous host call.
        unsafe {
            invoke(
                hash,
                args.as_ptr(),
                args.len(),
                result.as_mut_ptr(),
                result.len(),
            )
        }
    };

    pilot.markers.retain(|id, marker| {
        let handle = u64::from(marker.handle as u32);
        let mut present = [0];
        let mut coords = [0; 2];
        // Some live blips still return their position when the existence
        // query reports false. Check both before replacing a handle.
        if invoke(EXISTS, &[handle], &mut present)
            && present[0] as u32 == 0
            && invoke(GET_COORDS, &[handle], &mut coords)
            && coords[0] == 0
            && coords[1] as u32 == 0
        {
            return false;
        }
        if wanted.get(id) == Some(&marker.position) {
            return true;
        }
        // REMOVE_BLIP takes an i32 out-reference and zeros it on success.
        let mut handle = marker.handle;
        let arg = (&raw mut handle) as u64;
        !invoke(REMOVE, &[arg], &mut []) || handle != 0
    });

    for (id, position @ [x, y, z]) in wanted {
        let entry = pilot.markers.entry(id);
        let std::collections::btree_map::Entry::Vacant(entry) = entry else {
            continue;
        };
        let mut result = [0];
        if !invoke(ADD_FOR_COORDS, &marker_args(x, y, z), &mut result) {
            continue;
        }
        let handle = result[0] as i32;
        if handle == 0 {
            continue;
        }
        entry.insert(Marker { handle, position });
        tracing::info!(id, handle, x, y, z, "native mural blip created");
    }
    *ACTIVE.lock().unwrap_or_else(PoisonError::into_inner) = pilot
        .markers
        .iter()
        .map(|(&id, marker)| (id, marker.position))
        .collect();

    if toggled {
        if pilot.enabled && pilot.markers.is_empty() {
            report("Nenhum mural nativo visível. Confira o filtro Murais no mapa.");
        } else if pilot.enabled {
            report(&format!(
                "Murais no mapa nativo: {}. Abra o mapa.",
                pilot.markers.len()
            ));
        } else if pilot.markers.is_empty() {
            report("Teste de murais nativos desativado.");
        } else {
            report("Teste desativado. O jogo ainda está removendo os marcadores.");
        }
    }
}

fn marker_args(x: f32, y: f32, z: f32) -> [u64; 3] {
    // MAP::BLIP_ADD_FOR_COORDS takes the style and a packed Vec3 in two cells.
    let xy = u64::from(x.to_bits()) | (u64::from(y.to_bits()) << 32);
    [WAYPOINT_STYLE, xy, u64::from(z.to_bits())]
}

fn report(message: &str) {
    tracing::info!("{message}");
    if let Some(host) = crate::game::host()
        && let Some(toast) = host.toast
    {
        // SAFETY: the host borrows the message only during this call.
        unsafe { toast(host.ctx, Text::of(message), 5_000) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_arguments_use_packed_floats() {
        assert_eq!(
            marker_args(1.0, -2.0, 3.5),
            [WAYPOINT_STYLE, 0xC000_0000_3F80_0000, 0x4060_0000],
        );
    }
}
