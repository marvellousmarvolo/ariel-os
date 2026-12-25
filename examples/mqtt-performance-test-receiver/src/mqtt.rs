use crate::action::{Action, TOPIC_SEND};
use crate::channels::{ActionSub, EventPub};
use crate::event::{Event, TOPIC_RECV};

use ariel_os::{
    debug::log::{info, warn},
    mountain_mqtt::{
        client::{
            Client as _, ClientError, ClientReceivedEvent, ConnectionSettings, EventHandlerError,
            FromApplicationMessage,
        },
        client_state::ClientStateNoQueue,
        data::quality_of_service::QualityOfService,
    },
    mqtt::{
        handler_client::SyncEventHandler,
        poll_client::{self, PollClient, Settings},
    },
    net,
    time::Timer,
};
use embassy_futures::select::{Either, select};
use embassy_net::Ipv4Address;
use embassy_sync::blocking_mutex::raw::NoopRawMutex;

pub const TOPIC_ANNOUNCE: &str = "embassy-example-rp2040w-presence";

type PerfClient<'a> = PollClient<'a, ClientStateNoQueue, NoopRawMutex, 1024, 16>;

struct EventForwarder<'a> {
    event_pub: &'a mut EventPub,
}

impl<const P: usize> SyncEventHandler<P> for EventForwarder<'_> {
    fn handle_event(&mut self, event: ClientReceivedEvent<'_, P>) -> Result<(), EventHandlerError> {
        match event {
            ClientReceivedEvent::ApplicationMessage(message) => {
                let event = Event::from_application_message(&message)?;
                if self.event_pub.try_publish(event).is_err() {
                    warn!("Event channel full, dropping event");
                }
            }
            ClientReceivedEvent::Ack => {}
            ClientReceivedEvent::SubscriptionGrantedBelowMaximumQos {
                granted_qos,
                maximum_qos,
            } => warn!(
                "Subscription granted below maximum QoS, requested {:?}, received {:?}",
                maximum_qos, granted_qos
            ),
            ClientReceivedEvent::PublishedMessageHadNoMatchingSubscribers => {
                warn!("Published message had no matching subscribers")
            }
            ClientReceivedEvent::NoSubscriptionExisted => warn!("No subscription existed"),
        }
        Ok(())
    }
}

async fn session(
    client: PerfClient<'_>,
    uid: &'static str,
    event_pub: &mut EventPub,
    action_sub: &mut ActionSub,
) -> Result<(), ClientError> {
    let mut client = client;
    client
        .connect(&ConnectionSettings::unauthenticated(uid))
        .await?;

    let mut client = client.to_handler_client(EventForwarder { event_pub });

    client.subscribe(TOPIC_RECV, QualityOfService::Qos1).await?;
    client
        .publish(TOPIC_ANNOUNCE, b"true", QualityOfService::Qos1, false)
        .await?;
    info!("MQTT session ready");

    loop {
        match select(action_sub.next_message_pure(), client.receive()).await {
            Either::First(Action::Publish(timestamp)) => {
                client
                    .publish(
                        TOPIC_SEND,
                        &timestamp.to_be_bytes(),
                        QualityOfService::Qos1,
                        false,
                    )
                    .await?
            }
            Either::Second(result) => result?,
        }
    }
}

#[ariel_os::task]
pub async fn run(
    uid: &'static str,
    host: Ipv4Address,
    port: u16,
    mut event_pub: EventPub,
    mut action_sub: ActionSub,
) {
    let stack = net::network_stack().await.unwrap();

    info!("Waiting for the network stack to be up...");
    stack.wait_config_up().await;
    info!("Network stack is up!");

    let settings = Settings::new(host, port);

    loop {
        let client_function = async |client: PerfClient<'_>| {
            session(client, uid, &mut event_pub, &mut action_sub).await
        };

        if let Err(e) = poll_client::run_mqtt_connection(settings, stack, client_function).await {
            warn!("MQTT connection ended with {:?}, will reconnect", e);
        }

        Timer::after_secs(2).await;
    }
}
