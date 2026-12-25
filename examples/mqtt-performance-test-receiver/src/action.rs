use ariel_os::debug::log::defmt;

pub const TOPIC_SEND: &str = "perf_a";

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, defmt::Format)]
pub enum Action {
    Publish(u64),
}
