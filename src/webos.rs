//! One paired SSAP session. Only the worker owns the wire and issues requests.
use crate::{parse_level, parse_model, Failure};
use json::{object, JsonValue};
use std::time::Instant;

pub(crate) trait Wire {
    fn send(&mut self, text: String, deadline: Instant) -> Result<(), Failure>;
    fn receive(&mut self, deadline: Instant) -> Result<String, Failure>;
}

pub(crate) struct Session<W> {
    wire: W,
    sequence: u64,
}

impl<W: Wire> Session<W> {
    pub(crate) fn register(wire: W, key: &str, deadline: Instant) -> Result<Self, Failure> {
        if key.trim().is_empty() {
            return Err(Failure::Unavailable);
        }
        let manifest = json::parse(include_str!("../third_party/LGTVCompanion/manifest.json"))
            .map_err(|_| Failure::Unavailable)?;
        let mut session = Self { wire, sequence: 0 };
        let registration = object! {
            "type": "register",
            "payload": {
                "forcePairing": false, "pairingType": "PROMPT",
                "client-key": key, "manifest": manifest
            }
        };
        // Never retry without the existing key or accept a new pairing prompt.
        session.exchange("register_0", registration, "registered", deadline)?;
        Ok(session)
    }

    fn exchange(
        &mut self,
        id: &str,
        mut message: JsonValue,
        expected: &str,
        deadline: Instant,
    ) -> Result<JsonValue, Failure> {
        if Instant::now() >= deadline {
            return Err(Failure::Timeout);
        }
        message["id"] = id.into();
        self.wire.send(message.dump(), deadline)?;
        drop(message);
        while Instant::now() < deadline {
            let raw = self.wire.receive(deadline)?;
            let mut reply = json::parse(&raw).map_err(|_| Failure::Readback)?;
            if reply["id"].as_str() != Some(id) {
                continue;
            }
            if reply["type"].as_str() != Some(expected) || reply.has_key("error") {
                return Err(Failure::Unavailable);
            }
            let payload = reply["payload"].take();
            if !payload.is_object()
                || (payload.has_key("returnValue")
                    && payload["returnValue"].as_bool() != Some(true))
            {
                return Err(Failure::Readback);
            }
            return Ok(payload);
        }
        Err(Failure::Timeout)
    }

    fn request(
        &mut self,
        uri: &str,
        payload: JsonValue,
        deadline: Instant,
    ) -> Result<JsonValue, Failure> {
        self.sequence += 1;
        let id = format!("lgkeys_{}", self.sequence);
        let mut message = object! {"type": "request", "uri": format!("ssap://{uri}")};
        if !payload.is_null() {
            message["payload"] = payload;
        }
        self.exchange(&id, message, "response", deadline)
    }

    pub(crate) fn read(&mut self, deadline: Instant) -> Result<u8, Failure> {
        let payload = self.request(
            "settings/getSystemSettings",
            object! {"category": "picture", "keys": ["backlight"]},
            deadline,
        )?;
        let level = &payload["settings"]["backlight"];
        match level.as_str() {
            Some(s) if s.bytes().all(|b| b.is_ascii_digit()) => parse_level(s),
            _ => level.as_u8().filter(|&v| v <= 100),
        }
        .ok_or(Failure::Readback)
    }

    pub(crate) fn model(&mut self, deadline: Instant) -> Result<String, Failure> {
        let payload = self.request("system/getSystemInfo", JsonValue::Null, deadline)?;
        payload["modelName"]
            .as_str()
            .and_then(parse_model)
            .ok_or(Failure::Readback)
    }

    // Closing this request's alert invokes the setting change. Only a subsequent
    // read can verify it, even when both messages received positive replies.
    pub(crate) fn set(&mut self, level: u8, deadline: Instant) -> Result<(), Failure> {
        if level > 100 {
            return Err(Failure::Range);
        }
        let action = "luna://com.webos.settingsservice/setSystemSettings";
        let params = object! {"category": "picture", "settings": {"backlight": level.to_string()}};
        let handler = object! {"uri": action, "params": params.clone()};
        let created = self.request(
            "system.notifications/createAlert",
            object! {
                "message": " ",
                "buttons": [{"label": "", "onClick": action, "params": params.clone()}],
                "onclose": handler.clone(), "onfail": handler
            },
            deadline,
        )?;
        let alert = created["alertId"]
            .as_str()
            .filter(|s| !s.trim().is_empty() && s.len() <= 512)
            .ok_or(Failure::Readback)?;
        self.request(
            "system.notifications/closeAlert",
            object! {"alertId": alert},
            deadline,
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::VecDeque, time::Duration};

    #[derive(Default)]
    struct Mock {
        sent: Vec<JsonValue>,
        replies: VecDeque<String>,
    }

    impl Wire for Mock {
        fn send(&mut self, text: String, _: Instant) -> Result<(), Failure> {
            self.sent.push(json::parse(&text).unwrap());
            Ok(())
        }
        fn receive(&mut self, _: Instant) -> Result<String, Failure> {
            self.replies.pop_front().ok_or(Failure::Timeout)
        }
    }

    impl Mock {
        fn reply(&mut self, id: u64, payload: JsonValue) {
            self.replies.push_back(
                object! {"type":"response", "id":format!("lgkeys_{id}"), "payload":payload}.dump(),
            );
        }
    }

    fn deadline() -> Instant {
        Instant::now() + Duration::from_secs(5)
    }

    fn registered() -> Session<Mock> {
        let mut wire = Mock::default();
        wire.replies
            .push_back(object! {"type":"registered", "id":"register_0", "payload":{}}.dump());
        Session::register(wire, "synthetic", deadline()).unwrap()
    }

    #[test]
    fn requires_existing_registration() {
        assert!(matches!(
            Session::register(Mock::default(), " ", deadline()),
            Err(Failure::Unavailable)
        ));
        let mut wire = Mock::default();
        wire.replies.push_back(
            object! {"id":"register_0","type":"response","payload":{"pairingType":"PROMPT"}}.dump(),
        );
        assert!(matches!(
            Session::register(wire, "synthetic", deadline()),
            Err(Failure::Unavailable)
        ));
    }

    #[test]
    fn reads_only_matching_settings_and_model_replies() {
        let mut tv = registered();
        let wire = &mut tv.wire;
        assert_eq!(wire.sent[0]["payload"]["forcePairing"], false);
        assert_eq!(wire.sent[0]["payload"]["client-key"], "synthetic");
        wire.reply(1, object! {"settings":{"backlight":0}});
        wire.reply(1, object! {"settings":{"backlight":15}});
        wire.reply(
            2,
            object! {"returnValue":true,"settings":{"backlight":"100"}},
        );
        wire.reply(3, object! {"modelName":"Panel123"});
        assert_eq!(tv.read(deadline()), Ok(0));
        assert_eq!(tv.read(deadline()), Ok(100));
        assert_eq!(tv.model(deadline()).as_deref(), Ok("Panel123"));
        assert_eq!(tv.wire.sent[1]["uri"], "ssap://settings/getSystemSettings");
        assert_eq!(
            tv.wire.sent[1]["payload"],
            object! {"category":"picture", "keys":["backlight"]}
        );
        assert_eq!(tv.wire.sent[3]["uri"], "ssap://system/getSystemInfo");
        assert!(!tv.wire.sent[3].has_key("payload"));
    }

    #[test]
    fn closes_only_the_matching_alert_and_writes_only_backlight() {
        let mut tv = registered();
        assert_eq!(tv.set(101, deadline()), Err(Failure::Range));
        tv.wire.reply(0, object! {"alertId":"unrelated"});
        tv.wire.reply(1, object! {"alertId":"adapter-owned-42"});
        tv.wire.reply(2, object! {"returnValue":true});
        assert_eq!(tv.set(37, deadline()), Ok(()));
        let sent = &tv.wire.sent;
        assert_eq!(sent.len(), 3);
        assert_eq!(sent[1]["uri"], "ssap://system.notifications/createAlert");
        let params = object! {"category":"picture","settings":{"backlight":"37"}};
        let uri = "luna://com.webos.settingsservice/setSystemSettings";
        let payload = &sent[1]["payload"];
        assert_eq!(
            payload["onclose"],
            object! {"uri":uri,"params":params.clone()}
        );
        assert_eq!(payload["onfail"], payload["onclose"]);
        assert_eq!(payload["buttons"][0]["params"], params);
        assert_eq!(payload["buttons"][0]["onClick"], uri);
        assert_eq!(sent[2]["uri"], "ssap://system.notifications/closeAlert");
        assert_eq!(sent[2]["payload"], object! {"alertId":"adapter-owned-42"});
    }

    #[test]
    fn invalid_or_missing_replies_never_resend_a_write() {
        let mut tv = registered();
        tv.wire.reply(1, object! {"alertId":" "});
        assert_eq!(tv.set(10, deadline()), Err(Failure::Readback));
        tv.wire.reply(2, object! {"alertId":"owned"});
        assert_eq!(tv.set(20, deadline()), Err(Failure::Timeout));
        assert_eq!(tv.wire.sent.len(), 4);
        assert_eq!(tv.set(30, Instant::now()), Err(Failure::Timeout));
        assert_eq!(tv.wire.sent.len(), 4);
    }

    #[test]
    fn rejects_non_integer_levels_and_malformed_fields() {
        let mut tv = registered();
        for (i, payload) in [
            object! {},
            object! {"returnValue":"true", "settings":{"backlight":7}},
            object! {"returnValue":null, "settings":{"backlight":7}},
            object! {"settings":{"backlight":null}},
            object! {"settings":{"backlight":true}},
            object! {"settings":{"backlight":7.5}},
            object! {"settings":{"backlight":101}},
            object! {"settings":{"backlight":" 7"}},
            object! {"settings":{"backlight":[7]}},
        ]
        .into_iter()
        .enumerate()
        {
            tv.wire.reply(i as u64 + 1, payload);
            assert_eq!(tv.read(deadline()), Err(Failure::Readback));
        }
    }

    #[test]
    fn rejects_invalid_readbacks_and_errors() {
        let mut tv = registered();
        tv.wire
            .reply(1, object! {"returnValue":false,"settings":{"backlight":55}});
        tv.wire.reply(2, object! {"settings":{"brightness":55}});
        tv.wire.reply(3, object! {"settings":{"backlight":"101"}});
        tv.wire.reply(4, object! {"modelName":"invalid/label"});
        tv.wire.replies.push_back(
            object! {"id":"lgkeys_5","type":"error","payload":{"settings":{"backlight":55}}}.dump(),
        );
        for _ in 0..3 {
            assert_eq!(tv.read(deadline()), Err(Failure::Readback));
        }
        assert_eq!(tv.model(deadline()), Err(Failure::Readback));
        assert_eq!(tv.read(deadline()), Err(Failure::Unavailable));
    }
}
