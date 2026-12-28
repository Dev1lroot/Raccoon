// SPDX-License-Identifier: AGPL-3.0-or-later
//! What a page gets in place of what was blocked. An error would tell it
//! (and scripts that wait for a library would never go on), so requests
//! succeed: with nothing in them, or with a stand-in that has the functions
//! pages call and does nothing.

use raccoon_net::{Response, Url};

use super::kind;

/// A transparent pixel.
pub const PIXEL: &[u8] = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\x00\x00\x00!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";

const GA: &str = r#"(function(){var n=function(){},w=window,t={get:n,set:n,send:n};
var name=w.GoogleAnalyticsObject||"ga",old=w[name],q=old&&old.q||[];
var ga=function(){var a=arguments,l=a[a.length-1];if(l&&typeof l==="object"&&typeof l.hitCallback==="function"){try{l.hitCallback()}catch(e){}}else if(typeof l==="function"){try{l(t)}catch(e){}}};
ga.create=function(){return t};ga.getByName=function(){return t};ga.getAll=function(){return[t]};ga.remove=n;ga.loaded=true;w[name]=ga;
for(var i=0;i<q.length;i++)ga.apply(null,q[i]);
var G=w.gaplugins=w.gaplugins||{};G.Linker=function(){};G.Linker.prototype={autoLink:n,decorate:function(u){return u}}})();"#;

const GTM: &str = r#"(function(){var w=window,n=function(){},d=w.dataLayer=w.dataLayer||[];
w.ga=w.ga||n;w.google_tag_manager=w.google_tag_manager||{};
var run=function(x){if(!x||typeof x!=="object")return;var f=[x.eventCallback,x[2]&&x[2].event_callback];for(var i=0;i<f.length;i++)if(typeof f[i]==="function"){try{setTimeout(f[i],1)}catch(e){}}};
if(d.push){var p=d.push;d.push=function(){for(var i=0;i<arguments.length;i++)run(arguments[i]);return p.apply(d,arguments)};for(var i=0;i<d.length;i++)run(d[i]);
if(d.hide&&typeof d.hide.end==="function"){try{d.hide.end()}catch(e){}}}})();"#;

const GPT: &str = r#"(function(){var w=window,self=function(){return this},no=function(){},nul=function(){return null},arr=function(){return[]},str=function(){return""};
var Slot=function(a,s,i){this._a=a;this._s=s;this._i=i};
Slot.prototype={addService:self,clearCategoryExclusions:self,clearTargeting:self,defineSizeMapping:self,get:nul,getAdUnitPath:function(){return this._a||""},getAttributeKeys:arr,getCategoryExclusions:arr,getDomId:function(){return this._i||""},getSlotElementId:function(){return this._i||""},getSlotId:self,getSizes:arr,getTargeting:arr,getTargetingKeys:arr,getResponseInformation:nul,set:self,setCategoryExclusion:self,setClickUrl:self,setCollapseEmptyDiv:self,setConfig:no,setForceSafeFrame:self,setSafeFrameConfig:self,setTargeting:self,updateTargetingFromMap:self};
var slots=[],on={};
var fire=function(s){["slotRequested","slotResponseReceived","slotRenderEnded"].forEach(function(t){(on[t]||[]).forEach(function(f){try{f({isEmpty:true,slot:s,size:null,serviceName:"publisher_ads"})}catch(e){}})})};
var pub={addEventListener:function(t,f){(on[t]=on[t]||[]).push(f);return this},removeEventListener:function(t,f){on[t]=(on[t]||[]).filter(function(x){return x!==f})},clear:no,clearCategoryExclusions:self,clearTagForChildDirectedTreatment:self,clearTargeting:self,collapseEmptyDivs:no,defineOutOfPagePassback:function(){return new Slot},definePassback:function(){return new Slot},disableInitialLoad:no,display:no,enableAsyncRendering:no,enableLazyLoad:no,enableSingleRequest:no,enableSyncRendering:no,enableVideoAds:no,get:nul,getAttributeKeys:arr,getTargeting:arr,getTargetingKeys:arr,getSlots:function(){return slots},isInitialLoadDisabled:function(){return true},refresh:function(l){(l||slots).forEach(function(s){setTimeout(fire,1,s)})},set:self,setCategoryExclusion:self,setCentering:no,setCookieOptions:self,setForceSafeFrame:self,setLocation:self,setPrivacySettings:self,setPublisherProvidedId:self,setRequestNonPersonalizedAds:self,setSafeFrameConfig:self,setTagForChildDirectedTreatment:self,setTargeting:self,setVideoContent:self,updateCorrelator:no};
var chain=function(o,names){names.forEach(function(k){o[k]=self});return o};
var g=w.googletag=w.googletag||{},q=g.cmd||[];g.cmd=[];g.cmd.push=function(){for(var i=0;i<arguments.length;i++)try{arguments[i].call(w)}catch(e){}return 1};
var def=function(a,s,i){var x=new Slot(a,s,i);slots.push(x);return x};
g.apiReady=true;g.pubadsReady=true;g.pubads=function(){return pub};g.companionAds=function(){return{addEventListener:self,enableSyncLoading:no,setRefreshUnfilledSlots:no,getSlots:arr}};g.content=function(){return{addEventListener:self,setContent:no}};
g.defineSlot=def;g.defineOutOfPageSlot=function(a,i){return def(a,[],i)};g.destroySlots=function(){slots=[];return true};g.disablePublisherConsole=no;g.enableServices=no;g.getVersion=function(){return"202612010101"};g.openConsole=no;g.setAdIframeTitle=no;g.setConfig=no;
g.display=function(i){slots.forEach(function(s){if(s===i||s._i===i||i&&s._i===i.id)setTimeout(fire,1,s)})};
g.sizeMapping=function(){return{addSize:self,build:nul}};g.enums={OutOfPageFormat:{TOP_ANCHOR:2,BOTTOM_ANCHOR:3,REWARDED:4,INTERSTITIAL:5}};
for(var i=0;i<q.length;i++)g.cmd.push(q[i])})();"#;

const ADSENSE: &str = r#"(function(){var w=window,q=w.adsbygoogle&&!w.adsbygoogle.loaded&&w.adsbygoogle.length?[].slice.call(w.adsbygoogle):[];
var fill=function(){var l=document.querySelectorAll("ins.adsbygoogle:not([data-adsbygoogle-status])"),e=l[0];if(!e)return;e.setAttribute("data-adsbygoogle-status","done");e.setAttribute("data-ad-status","filled")};
w.adsbygoogle={loaded:true,length:0,push:function(){this.length++;fill()}};for(var i=0;i<q.length;i++)w.adsbygoogle.push(q[i])})();"#;

const FB: &str = r#"(function(){var w=window,f=function(){};f.callMethod=f;f.push=f;f.loaded=true;f.version="2.0";f.queue=[];f.getState=function(){return{pixels:[]}};w._fbq=w._fbq||f;w.fbq=f})();"#;

const APSTAG: &str = r#"(function(){var w=window,n=function(){},q=w.apstag&&w.apstag._Q||[];
w.apstag={_Q:[],init:function(c,f){if(typeof f==="function")f()},fetchBids:function(c,f){if(typeof f==="function")setTimeout(f,1,[])},setDisplayBids:n,targetingKeys:function(){return[]},renderImp:n,dpa:n,rpa:n,upa:n};
q.forEach(function(c){var a=c[1]||[];if(c[0]==="i")w.apstag.init(a[0],a[1]);if(c[0]==="f")w.apstag.fetchBids(a[0],a[1])})})();"#;

const IMA: &str = r#"(function(){var w=window,n=function(){};
var E=function(){this._l={}};E.prototype={addEventListener:function(t,f,o,s){[].concat(t).forEach(function(k){(this._l[k]=this._l[k]||[]).push([f,s])},this)},removeEventListener:function(t,f){this._l[t]=(this._l[t]||[]).filter(function(x){return x[0]!==f})},_fire:function(t,e){(this._l[t]||[]).slice().forEach(function(x){try{x[0].call(x[1]||w,e)}catch(z){setTimeout(function(){throw z})}})}};
var cls=function(props,base){var C=function(){if(base)base.call(this)};C.prototype=Object.create(base?base.prototype:Object.prototype);Object.assign(C.prototype,props);C.prototype.constructor=C;return C};
var AdErr=cls({getErrorCode:function(){return 1009},getInnerError:function(){return null},getMessage:function(){return"The VAST response document is empty."},getType:function(){return"adLoadError"},getVastErrorCode:function(){return 303},toString:function(){return"AdError 1009: The VAST response document is empty."}});
AdErr.Type={AD_LOAD:"adLoadError",AD_PLAY:"adPlayError"};AdErr.ErrorCode={VAST_EMPTY_RESPONSE:1009,UNKNOWN_ERROR:900};
var ErrEv=function(c){this.type="adError";this._c=c};ErrEv.prototype={getError:function(){return new AdErr},getUserRequestContext:function(){return this._c||{}}};ErrEv.Type={AD_ERROR:"adError"};
var Loader=cls({contentComplete:n,destroy:n,getSettings:function(){return settings},getVersion:function(){return"3.700.0"},requestAds:function(r,c){var s=this;setTimeout(function(){s._fire("adError",new ErrEv(c))},1)}},E);
var Settings=cls({getCompanionBackfill:n,getDisableCustomPlaybackForIOS10Plus:n,getLocale:function(){return"en"},getNumRedirects:function(){return 4},getPlayerType:function(){return""},getPlayerVersion:function(){return""},getPpid:n,getVpaidMode:n,isCookiesEnabled:function(){return true},setAutoPlayAdBreaks:n,setCompanionBackfill:n,setCookiesEnabled:n,setDisableCustomPlaybackForIOS10Plus:n,setFeatureFlags:n,setIsVpaidAdapter:n,setLocale:n,setNumRedirects:n,setPageCorrelator:n,setPlayerType:n,setPlayerVersion:n,setPpid:n,setSessionId:n,setStreamCorrelator:n,setVpaidAllowed:n,setVpaidMode:n});
Settings.VpaidMode={DISABLED:0,ENABLED:1,INSECURE:2};Settings.CompanionBackfillMode={ALWAYS:"always",ON_MASTER_AD:"on_master_ad"};var settings=new Settings;
var types={AD_BREAK_READY:"adBreakReady",AD_BUFFERING:"adBuffering",AD_CAN_PLAY:"adCanPlay",AD_METADATA:"adMetadata",AD_PROGRESS:"adProgress",ALL_ADS_COMPLETED:"allAdsCompleted",CLICK:"click",COMPLETE:"complete",CONTENT_PAUSE_REQUESTED:"contentPauseRequested",CONTENT_RESUME_REQUESTED:"contentResumeRequested",DURATION_CHANGE:"durationChange",FIRST_QUARTILE:"firstQuartile",IMPRESSION:"impression",INTERACTION:"interaction",LINEAR_CHANGED:"linearChanged",LOADED:"loaded",LOG:"log",MIDPOINT:"midpoint",PAUSED:"pause",RESUMED:"resume",SKIPPABLE_STATE_CHANGED:"skippableStateChanged",SKIPPED:"skip",STARTED:"start",THIRD_QUARTILE:"thirdQuartile",USER_CLOSE:"userClose",VIDEO_CLICKED:"videoClicked",VIDEO_ICON_CLICKED:"videoIconClicked",VIEWABLE_IMPRESSION:"viewable_impression",VOLUME_CHANGED:"volumeChange",VOLUME_MUTED:"mute"};
var Ev=cls({});Ev.Type=types;var Loaded=cls({});Loaded.Type={ADS_MANAGER_LOADED:"adsManagerLoaded"};
var g=w.google=w.google||{},old=g.ima||{};
g.ima=Object.assign(old,{AdDisplayContainer:cls({destroy:n,initialize:n}),AdError:AdErr,AdErrorEvent:ErrEv,AdEvent:Ev,AdPodInfo:cls({}),AdProgressEvent:cls({}),AdsLoader:Loader,AdsManager:cls({},E),AdsManagerLoadedEvent:Loaded,AdsRenderingSettings:cls({}),AdsRequest:cls({setAdWillAutoPlay:n,setAdWillPlayMuted:n,setContinuousPlayback:n}),CompanionAdSelectionSettings:cls({}),ImaSdkSettings:Settings,OmidAccessMode:{},UiElements:{AD_ATTRIBUTION:"adAttribution",COUNTDOWN:"countdown"},ViewMode:{FULLSCREEN:"fullscreen",NORMAL:"normal"},VERSION:"3.700.0",settings:settings})})();"#;

const COMSCORE: &str = r#"(function(){var n=function(){};window.COMSCORE={beacon:n,purge:function(){window._comscore=[]}};window.udm_=n;window._comscore=[]})();"#;

/// Libraries that find blockers: this one says there is none.
const NO_BLOCKER_FOUND: &str = r#"(function(){var w=window,F=function(){};
F.prototype={_no:[],setOption:function(){return this},check:function(){var s=this;setTimeout(function(){s._no.forEach(function(f){try{f()}catch(e){}})},1);return true},emitEvent:function(){return this},clearEvent:function(){},on:function(d,f){if(!d)this._no.push(f);return this},onDetected:function(){return this},onNotDetected:function(f){this._no.push(f);this.check();return this}};
["FuckAdBlock","BlockAdBlock","SniffAdBlock","AdBlocker"].forEach(function(k){w[k]=F});
["fuckAdBlock","blockAdBlock","sniffAdBlock","adblockDetector"].forEach(function(k){w[k]=new F});w.canRunAds=true;w.isAdBlockActive=false})();"#;

const POPADS: &str = r#"(function(){try{["PopAds","popns"].forEach(function(k){delete window[k];Object.defineProperty(window,k,{value:{}})})}catch(e){}})();"#;

const PREBID: &str = "window.canRunAds=true;window.isAdBlockActive=false;";

const VAST: &str = r#"<?xml version="1.0" encoding="UTF-8"?><VAST version="4.0"></VAST>"#;
const VMAP: &str = r#"<?xml version="1.0" encoding="UTF-8"?><vmap:VMAP xmlns:vmap="http://www.iab.net/videosuite/vmap" version="1.0"></vmap:VMAP>"#;

/// The stand-in with this name in uBlock Origin's lists.
fn script(name: &str) -> Option<&'static str> {
    Some(match name {
        "google-analytics_analytics.js" | "google-analytics.com/analytics.js" => GA,
        "googletagmanager_gtm.js" | "googletagmanager.com/gtm.js" | "google-analytics_ga.js" => GTM,
        "googletagservices_gpt.js" | "googletagservices.com/gpt.js" => GPT,
        "googlesyndication_adsbygoogle.js" | "googlesyndication.com/adsbygoogle.js" => ADSENSE,
        "google-ima.js" => IMA,
        "amazon_apstag.js" => APSTAG,
        "scorecardresearch_beacon.js" | "scorecardresearch.com/beacon.js" => COMSCORE,
        "nofab.js" | "fuckadblock.js-3.2.0" | "nobab.js" | "bab-defuser.js" => NO_BLOCKER_FOUND,
        "popads.js" | "popads-dummy.js" | "popads.net.js" => POPADS,
        "prebid-ads.js" => PREBID,
        "doubleclick_instream_ad_status.js" => "window.google_ad_status=1;",
        _ => return None,
    })
}

/// Libraries by their address, for rules that name no stand-in.
fn known(url: &Url) -> Option<&'static str> {
    let host = url.host_str()?;
    let google = ["googletagservices.com", "doubleclick.net", "googlesyndication.com", "googletagmanager.com", "google-analytics.com", "googleapis.com"].iter().any(|d| super::rule::within(host, d));
    let file = url.path().rsplit('/').next()?;
    Some(match file {
        "gpt.js" | "pubads_impl.js" if google => GPT,
        "adsbygoogle.js" if google => ADSENSE,
        "analytics.js" if google => GA,
        "gtm.js" | "js" | "ga.js" if google => GTM,
        "ima3.js" | "ima3_dai.js" if google => IMA,
        "fbevents.js" if super::rule::within(host, "facebook.net") => FB,
        "apstag.js" => APSTAG,
        "fuckadblock.js" | "blockadblock.js" | "fuckadblock.min.js" | "blockadblock.min.js" => NO_BLOCKER_FOUND,
        _ => return None,
    })
}

pub fn to(url: &Url, k: u16, name: Option<&str>) -> Response {
    let (mime, body): (&str, &[u8]) = match name {
        Some(n) if script(n).is_some() => ("application/javascript", script(n).unwrap_or("").as_bytes()),
        Some(n) if n.contains("vast") => ("text/xml", VAST.as_bytes()),
        Some(n) if n.contains("vmap") => ("text/xml", VMAP.as_bytes()),
        _ => match k {
            kind::SCRIPT => ("application/javascript", known(url).unwrap_or("").as_bytes()),
            kind::IMAGE => ("image/gif", PIXEL),
            kind::STYLE => ("text/css", b""),
            kind::FRAME => ("text/html", b"<!DOCTYPE html><html><head></head><body></body></html>"),
            kind::MEDIA => ("video/mp4", b""),
            // Asked for with fetch(): what a script element would get.
            kind::XHR if url.path().ends_with(".js") => ("application/javascript", known(url).unwrap_or("").as_bytes()),
            _ => ("text/plain", b""),
        },
    };
    Response { url: url.clone(), status: 200, content_type: format!("{mime}; charset=utf-8"), body: body.to_vec(), shared: true, headers: vec![("content-type".into(), format!("{mime}; charset=utf-8"))], ..Response::default() }
}
