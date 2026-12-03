use serde_json::{Value, json};

/// A deliberately plain, native analysis sheet. No panels or nested cards.
pub fn frame_budget() -> Value {
    json!({"version":2,"root":"sheet","state":{
        "/calls":120,"/cost":0.08,"/layout":2.4,"/paint":1.6
    },"components":[
        {"id":"sheet","type":"Column","label":"Frame budget analyzer","children":["intro","summary","plot","controls","note"]},
        {"id":"intro","type":"Column","label":"Introduction","children":["title","subtitle"]},
        {"id":"title","type":"Heading","label":"Frame budget"},
        {"id":"subtitle","type":"Text","label":"Explore draw cost within a 60 Hz frame. Values are a local model, not live telemetry."},
        {"id":"summary","type":"Column","label":"Frame costs","children":["total","breakdown"]},
        {"id":"total","type":"Metric","label":"Estimated frame time","unit":"ms","prominent":true,"value":{"sum":[{"multiply":["/calls","/cost"]},"/layout","/paint"]}},
        {"id":"breakdown","type":"Row","label":"Stage breakdown","children":["draw","layout","paint"]},
        {"id":"draw","type":"Metric","label":"Draw work","unit":"ms","value":{"multiply":["/calls","/cost"]}},
        {"id":"layout","type":"Metric","label":"Layout","unit":"ms","value":"/layout"},
        {"id":"paint","type":"Metric","label":"Paint","unit":"ms","value":"/paint"},
        {"id":"plot","type":"Column","label":"Visualization","children":["drawbar","stages"]},
        {"id":"drawbar","type":"Bar","label":"Total / 16.67 ms frame budget","unit":"ms","value":{"sum":[{"multiply":["/calls","/cost"]},"/layout","/paint"]},"max":16.67},
        {"id":"stages","type":"Chart","label":"Stage costs · draw / layout / paint","unit":"ms","values":[{"multiply":["/calls","/cost"]},"/layout","/paint"],"max":16.67},
        {"id":"controls","type":"Column","label":"Assumptions","children":["controltitle","calls","cost"]},
        {"id":"controltitle","type":"Text","label":"Adjust the workload"},
        {"id":"calls","type":"Number","label":"Draw calls","path":"/calls","min":20,"max":240,"step":20},
        {"id":"cost","type":"Number","label":"Cost per call","unit":"ms","path":"/cost","min":0.02,"max":0.16,"step":0.02},
        {"id":"note","type":"Text","label":"Full width is one 60 Hz frame. Reduce draw calls or cost per call to stay within 16.67 ms."}
    ]})
}
