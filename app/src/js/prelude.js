// SPDX-License-Identifier: AGPL-3.0-or-later
// Raccoon's Web API layer. It runs inside each page's sandboxed QuickJS
// runtime, on top of the native `__rc` host object, which only exposes
// operations on node ids of this page's own document.
(function () {
  "use strict";
  const H = globalThis.__rc;
  delete globalThis.__rc;
  const G = globalThis;
  // Pages may lose these to their Content-Security-Policy; this layer does not.
  const Function = G.Function, eval_ = G.eval;
  let NO_EVAL = false;
  function noEval(w) {
    const refuse = (kind, text) => {
      H.cspEval(text);
      throw new w.EvalError("call to " + kind + "() blocked by CSP");
    };
    const swap = f => { NATIVE.add(f); return f; };
    w.eval = swap({ eval(x) { return typeof x === "string" ? refuse("eval", x) : x; } }.eval);
    Object.defineProperty(w, "eval", { enumerable: false });
    const kinds = new w.Function("return [function () {}, async function () {}, function* () {}, async function* () {}]")();
    for (const k of kinds) {
      const proto = Object.getPrototypeOf(k), old = proto.constructor;
      const F = swap(function (...a) { refuse("Function", a.length ? String(a[a.length - 1]) : ""); });
      Object.defineProperty(F, "name", { value: old.name, configurable: true });
      Object.defineProperty(F, "length", { value: 1, configurable: true });
      Object.defineProperty(F, "prototype", { value: proto, writable: false, enumerable: false, configurable: false });
      Object.defineProperty(proto, "constructor", { value: F, writable: true, configurable: true, enumerable: false });
      if (old === w.Function || old.name === "Function") Object.defineProperty(w, "Function", { value: F, writable: true, configurable: true, enumerable: false });
    }
  }
  H.hookNoEval = () => { NO_EVAL = true; noEval(G); };

  // ---------------------------------------------------------------------
  // Events
  // ---------------------------------------------------------------------
  // Firefox's event interfaces: [name, parent, constructor (0 illegal, n args), members, static constants].
  // Generated from Firefox 162's own prototypes; member order matters to pages that enumerate them.
  const EVENT_TABLE = [["Event","",1,[["composedPath","f",0],["stopPropagation","f",0],["stopImmediatePropagation","f",0],["preventDefault","f",0],["initEvent","f",1],["type","g","x"],["target","g",null],["srcElement","g",null],["currentTarget","g",null],["eventPhase","g",0],["bubbles","g",false],["cancelable","g",false],["returnValue","gs",true],["defaultPrevented","g",false],["composed","g",false],["timeStamp","g",44],["cancelBubble","gs",false],["originalTarget","g",null],["explicitOriginalTarget","g",null],["NONE","v",0],["CAPTURING_PHASE","v",1],["AT_TARGET","v",2],["BUBBLING_PHASE","v",3],["ALT_MASK","v",1],["CONTROL_MASK","v",2],["SHIFT_MASK","v",4],["META_MASK","v",8]],["NONE","CAPTURING_PHASE","AT_TARGET","BUBBLING_PHASE","ALT_MASK","CONTROL_MASK","SHIFT_MASK","META_MASK"]],["AnimationEvent","Event",1,[["animationName","g",""],["elapsedTime","g",0],["pseudoElement","g",""],["animation","g",null]],[]],["AnimationPlaybackEvent","Event",1,[["currentTime","g",null],["timelineTime","g",null]],[]],["AudioProcessingEvent","Event",0,[["playbackTime","g",["?"]],["inputBuffer","g",["?"]],["outputBuffer","g",["?"]]],[]],["BeforeUnloadEvent","Event",0,[["returnValue","gs",["?"]]],[]],["BlobEvent","Event",2,[["data","g",["?"]]],[]],["ClipboardEvent","Event",1,[["clipboardData","g",["O"]]],[]],["CloseEvent","Event",1,[["wasClean","g",false],["code","g",0],["reason","g",""]],[]],["CommandEvent","Event",1,[["command","g",""],["source","g",null]],[]],["UIEvent","Event",1,[["initUIEvent","f",1],["view","g",null],["detail","g",0],["layerX","g",0],["layerY","g",0],["which","g",0],["rangeParent","g",null],["rangeOffset","g",0],["SCROLL_PAGE_UP","v",-32768],["SCROLL_PAGE_DOWN","v",32768]],["SCROLL_PAGE_UP","SCROLL_PAGE_DOWN"]],["CompositionEvent","UIEvent",1,[["initCompositionEvent","f",1],["data","g",""]],[]],["ContentVisibilityAutoStateChangeEvent","Event",1,[["skipped","g",false]],[]],["CookieChangeEvent","Event",1,[["changed","g",["A"]],["deleted","g",["A"]]],[]],["CustomEvent","Event",1,[["initCustomEvent","f",1],["detail","g",null]],[]],["DeviceMotionEvent","Event",1,[["initDeviceMotionEvent","f",1],["acceleration","g",["O"]],["accelerationIncludingGravity","g",["O"]],["rotationRate","g",["O"]],["interval","g",null]],[]],["DeviceOrientationEvent","Event",1,[["initDeviceOrientationEvent","f",1],["alpha","g",null],["beta","g",null],["gamma","g",null],["absolute","g",false]],[]],["DocumentPictureInPictureEvent","Event",2,[["window","g",["?"]]],[]],["MouseEvent","UIEvent",1,[["initMouseEvent","f",1],["getModifierState","f",1],["initNSMouseEvent","f",1],["screenX","g",0],["screenY","g",0],["pageX","g",0],["pageY","g",0],["clientX","g",0],["clientY","g",0],["x","g",0],["y","g",0],["offsetX","g",0],["offsetY","g",0],["ctrlKey","g",false],["shiftKey","g",false],["altKey","g",false],["metaKey","g",false],["button","g",0],["buttons","g",0],["relatedTarget","g",null],["movementX","g",0],["movementY","g",0],["mozPressure","g",0],["mozInputSource","g",0],["MOZ_SOURCE_UNKNOWN","v",0],["MOZ_SOURCE_MOUSE","v",1],["MOZ_SOURCE_PEN","v",2],["MOZ_SOURCE_ERASER","v",3],["MOZ_SOURCE_CURSOR","v",4],["MOZ_SOURCE_TOUCH","v",5],["MOZ_SOURCE_KEYBOARD","v",6]],["MOZ_SOURCE_UNKNOWN","MOZ_SOURCE_MOUSE","MOZ_SOURCE_PEN","MOZ_SOURCE_ERASER","MOZ_SOURCE_CURSOR","MOZ_SOURCE_TOUCH","MOZ_SOURCE_KEYBOARD"]],["DragEvent","MouseEvent",1,[["initDragEvent","f",1],["dataTransfer","g",null]],[]],["ErrorEvent","Event",1,[["message","g",""],["filename","g",""],["lineno","g",0],["colno","g",0],["error","g",["U"]]],[]],["FocusEvent","UIEvent",1,[["relatedTarget","g",null]],[]],["FontFaceSetLoadEvent","Event",1,[["fontfaces","g",["A"]]],[]],["FormDataEvent","Event",1,[["formData","g",["?"]]],[]],["GamepadEvent","Event",1,[["gamepad","g",null]],[]],["HashChangeEvent","Event",1,[["oldURL","g",""],["newURL","g",""]],[]],["IDBVersionChangeEvent","Event",1,[["oldVersion","g",0],["newVersion","g",null]],[]],["InputEvent","UIEvent",1,[["getTargetRanges","f",0],["isComposing","g",false],["inputType","g",""],["data","g",null],["dataTransfer","g",null]],[]],["KeyboardEvent","UIEvent",1,[["getModifierState","f",1],["initKeyboardEvent","f",1],["charCode","g",0],["keyCode","g",0],["altKey","g",false],["ctrlKey","g",false],["shiftKey","g",false],["metaKey","g",false],["location","g",0],["repeat","g",false],["isComposing","g",false],["key","g",""],["code","g",""],["DOM_KEY_LOCATION_STANDARD","v",0],["DOM_KEY_LOCATION_LEFT","v",1],["DOM_KEY_LOCATION_RIGHT","v",2],["DOM_KEY_LOCATION_NUMPAD","v",3],["DOM_VK_CANCEL","v",3],["DOM_VK_HELP","v",6],["DOM_VK_BACK_SPACE","v",8],["DOM_VK_TAB","v",9],["DOM_VK_CLEAR","v",12],["DOM_VK_RETURN","v",13],["DOM_VK_SHIFT","v",16],["DOM_VK_CONTROL","v",17],["DOM_VK_ALT","v",18],["DOM_VK_PAUSE","v",19],["DOM_VK_CAPS_LOCK","v",20],["DOM_VK_KANA","v",21],["DOM_VK_HANGUL","v",21],["DOM_VK_EISU","v",22],["DOM_VK_JUNJA","v",23],["DOM_VK_FINAL","v",24],["DOM_VK_HANJA","v",25],["DOM_VK_KANJI","v",25],["DOM_VK_ESCAPE","v",27],["DOM_VK_CONVERT","v",28],["DOM_VK_NONCONVERT","v",29],["DOM_VK_ACCEPT","v",30],["DOM_VK_MODECHANGE","v",31],["DOM_VK_SPACE","v",32],["DOM_VK_PAGE_UP","v",33],["DOM_VK_PAGE_DOWN","v",34],["DOM_VK_END","v",35],["DOM_VK_HOME","v",36],["DOM_VK_LEFT","v",37],["DOM_VK_UP","v",38],["DOM_VK_RIGHT","v",39],["DOM_VK_DOWN","v",40],["DOM_VK_SELECT","v",41],["DOM_VK_PRINT","v",42],["DOM_VK_EXECUTE","v",43],["DOM_VK_PRINTSCREEN","v",44],["DOM_VK_INSERT","v",45],["DOM_VK_DELETE","v",46],["DOM_VK_0","v",48],["DOM_VK_1","v",49],["DOM_VK_2","v",50],["DOM_VK_3","v",51],["DOM_VK_4","v",52],["DOM_VK_5","v",53],["DOM_VK_6","v",54],["DOM_VK_7","v",55],["DOM_VK_8","v",56],["DOM_VK_9","v",57],["DOM_VK_COLON","v",58],["DOM_VK_SEMICOLON","v",59],["DOM_VK_LESS_THAN","v",60],["DOM_VK_EQUALS","v",61],["DOM_VK_GREATER_THAN","v",62],["DOM_VK_QUESTION_MARK","v",63],["DOM_VK_AT","v",64],["DOM_VK_A","v",65],["DOM_VK_B","v",66],["DOM_VK_C","v",67],["DOM_VK_D","v",68],["DOM_VK_E","v",69],["DOM_VK_F","v",70],["DOM_VK_G","v",71],["DOM_VK_H","v",72],["DOM_VK_I","v",73],["DOM_VK_J","v",74],["DOM_VK_K","v",75],["DOM_VK_L","v",76],["DOM_VK_M","v",77],["DOM_VK_N","v",78],["DOM_VK_O","v",79],["DOM_VK_P","v",80],["DOM_VK_Q","v",81],["DOM_VK_R","v",82],["DOM_VK_S","v",83],["DOM_VK_T","v",84],["DOM_VK_U","v",85],["DOM_VK_V","v",86],["DOM_VK_W","v",87],["DOM_VK_X","v",88],["DOM_VK_Y","v",89],["DOM_VK_Z","v",90],["DOM_VK_WIN","v",91],["DOM_VK_CONTEXT_MENU","v",93],["DOM_VK_SLEEP","v",95],["DOM_VK_NUMPAD0","v",96],["DOM_VK_NUMPAD1","v",97],["DOM_VK_NUMPAD2","v",98],["DOM_VK_NUMPAD3","v",99],["DOM_VK_NUMPAD4","v",100],["DOM_VK_NUMPAD5","v",101],["DOM_VK_NUMPAD6","v",102],["DOM_VK_NUMPAD7","v",103],["DOM_VK_NUMPAD8","v",104],["DOM_VK_NUMPAD9","v",105],["DOM_VK_MULTIPLY","v",106],["DOM_VK_ADD","v",107],["DOM_VK_SEPARATOR","v",108],["DOM_VK_SUBTRACT","v",109],["DOM_VK_DECIMAL","v",110],["DOM_VK_DIVIDE","v",111],["DOM_VK_F1","v",112],["DOM_VK_F2","v",113],["DOM_VK_F3","v",114],["DOM_VK_F4","v",115],["DOM_VK_F5","v",116],["DOM_VK_F6","v",117],["DOM_VK_F7","v",118],["DOM_VK_F8","v",119],["DOM_VK_F9","v",120],["DOM_VK_F10","v",121],["DOM_VK_F11","v",122],["DOM_VK_F12","v",123],["DOM_VK_F13","v",124],["DOM_VK_F14","v",125],["DOM_VK_F15","v",126],["DOM_VK_F16","v",127],["DOM_VK_F17","v",128],["DOM_VK_F18","v",129],["DOM_VK_F19","v",130],["DOM_VK_F20","v",131],["DOM_VK_F21","v",132],["DOM_VK_F22","v",133],["DOM_VK_F23","v",134],["DOM_VK_F24","v",135],["DOM_VK_NUM_LOCK","v",144],["DOM_VK_SCROLL_LOCK","v",145],["DOM_VK_WIN_OEM_FJ_JISHO","v",146],["DOM_VK_WIN_OEM_FJ_MASSHOU","v",147],["DOM_VK_WIN_OEM_FJ_TOUROKU","v",148],["DOM_VK_WIN_OEM_FJ_LOYA","v",149],["DOM_VK_WIN_OEM_FJ_ROYA","v",150],["DOM_VK_CIRCUMFLEX","v",160],["DOM_VK_EXCLAMATION","v",161],["DOM_VK_DOUBLE_QUOTE","v",162],["DOM_VK_HASH","v",163],["DOM_VK_DOLLAR","v",164],["DOM_VK_PERCENT","v",165],["DOM_VK_AMPERSAND","v",166],["DOM_VK_UNDERSCORE","v",167],["DOM_VK_OPEN_PAREN","v",168],["DOM_VK_CLOSE_PAREN","v",169],["DOM_VK_ASTERISK","v",170],["DOM_VK_PLUS","v",171],["DOM_VK_PIPE","v",172],["DOM_VK_HYPHEN_MINUS","v",173],["DOM_VK_OPEN_CURLY_BRACKET","v",174],["DOM_VK_CLOSE_CURLY_BRACKET","v",175],["DOM_VK_TILDE","v",176],["DOM_VK_VOLUME_MUTE","v",181],["DOM_VK_VOLUME_DOWN","v",182],["DOM_VK_VOLUME_UP","v",183],["DOM_VK_COMMA","v",188],["DOM_VK_PERIOD","v",190],["DOM_VK_SLASH","v",191],["DOM_VK_BACK_QUOTE","v",192],["DOM_VK_OPEN_BRACKET","v",219],["DOM_VK_BACK_SLASH","v",220],["DOM_VK_CLOSE_BRACKET","v",221],["DOM_VK_QUOTE","v",222],["DOM_VK_META","v",224],["DOM_VK_ALTGR","v",225],["DOM_VK_WIN_ICO_HELP","v",227],["DOM_VK_WIN_ICO_00","v",228],["DOM_VK_PROCESSKEY","v",229],["DOM_VK_WIN_ICO_CLEAR","v",230],["DOM_VK_WIN_OEM_RESET","v",233],["DOM_VK_WIN_OEM_JUMP","v",234],["DOM_VK_WIN_OEM_PA1","v",235],["DOM_VK_WIN_OEM_PA2","v",236],["DOM_VK_WIN_OEM_PA3","v",237],["DOM_VK_WIN_OEM_WSCTRL","v",238],["DOM_VK_WIN_OEM_CUSEL","v",239],["DOM_VK_WIN_OEM_ATTN","v",240],["DOM_VK_WIN_OEM_FINISH","v",241],["DOM_VK_WIN_OEM_COPY","v",242],["DOM_VK_WIN_OEM_AUTO","v",243],["DOM_VK_WIN_OEM_ENLW","v",244],["DOM_VK_WIN_OEM_BACKTAB","v",245],["DOM_VK_ATTN","v",246],["DOM_VK_CRSEL","v",247],["DOM_VK_EXSEL","v",248],["DOM_VK_EREOF","v",249],["DOM_VK_PLAY","v",250],["DOM_VK_ZOOM","v",251],["DOM_VK_PA1","v",253],["DOM_VK_WIN_OEM_CLEAR","v",254]],["DOM_KEY_LOCATION_STANDARD","DOM_KEY_LOCATION_LEFT","DOM_KEY_LOCATION_RIGHT","DOM_KEY_LOCATION_NUMPAD","DOM_VK_CANCEL","DOM_VK_HELP","DOM_VK_BACK_SPACE","DOM_VK_TAB","DOM_VK_CLEAR","DOM_VK_RETURN","DOM_VK_SHIFT","DOM_VK_CONTROL","DOM_VK_ALT","DOM_VK_PAUSE","DOM_VK_CAPS_LOCK","DOM_VK_KANA","DOM_VK_HANGUL","DOM_VK_EISU","DOM_VK_JUNJA","DOM_VK_FINAL","DOM_VK_HANJA","DOM_VK_KANJI","DOM_VK_ESCAPE","DOM_VK_CONVERT","DOM_VK_NONCONVERT","DOM_VK_ACCEPT","DOM_VK_MODECHANGE","DOM_VK_SPACE","DOM_VK_PAGE_UP","DOM_VK_PAGE_DOWN","DOM_VK_END","DOM_VK_HOME","DOM_VK_LEFT","DOM_VK_UP","DOM_VK_RIGHT","DOM_VK_DOWN","DOM_VK_SELECT","DOM_VK_PRINT","DOM_VK_EXECUTE","DOM_VK_PRINTSCREEN","DOM_VK_INSERT","DOM_VK_DELETE","DOM_VK_0","DOM_VK_1","DOM_VK_2","DOM_VK_3","DOM_VK_4","DOM_VK_5","DOM_VK_6","DOM_VK_7","DOM_VK_8","DOM_VK_9","DOM_VK_COLON","DOM_VK_SEMICOLON","DOM_VK_LESS_THAN","DOM_VK_EQUALS","DOM_VK_GREATER_THAN","DOM_VK_QUESTION_MARK","DOM_VK_AT","DOM_VK_A","DOM_VK_B","DOM_VK_C","DOM_VK_D","DOM_VK_E","DOM_VK_F","DOM_VK_G","DOM_VK_H","DOM_VK_I","DOM_VK_J","DOM_VK_K","DOM_VK_L","DOM_VK_M","DOM_VK_N","DOM_VK_O","DOM_VK_P","DOM_VK_Q","DOM_VK_R","DOM_VK_S","DOM_VK_T","DOM_VK_U","DOM_VK_V","DOM_VK_W","DOM_VK_X","DOM_VK_Y","DOM_VK_Z","DOM_VK_WIN","DOM_VK_CONTEXT_MENU","DOM_VK_SLEEP","DOM_VK_NUMPAD0","DOM_VK_NUMPAD1","DOM_VK_NUMPAD2","DOM_VK_NUMPAD3","DOM_VK_NUMPAD4","DOM_VK_NUMPAD5","DOM_VK_NUMPAD6","DOM_VK_NUMPAD7","DOM_VK_NUMPAD8","DOM_VK_NUMPAD9","DOM_VK_MULTIPLY","DOM_VK_ADD","DOM_VK_SEPARATOR","DOM_VK_SUBTRACT","DOM_VK_DECIMAL","DOM_VK_DIVIDE","DOM_VK_F1","DOM_VK_F2","DOM_VK_F3","DOM_VK_F4","DOM_VK_F5","DOM_VK_F6","DOM_VK_F7","DOM_VK_F8","DOM_VK_F9","DOM_VK_F10","DOM_VK_F11","DOM_VK_F12","DOM_VK_F13","DOM_VK_F14","DOM_VK_F15","DOM_VK_F16","DOM_VK_F17","DOM_VK_F18","DOM_VK_F19","DOM_VK_F20","DOM_VK_F21","DOM_VK_F22","DOM_VK_F23","DOM_VK_F24","DOM_VK_NUM_LOCK","DOM_VK_SCROLL_LOCK","DOM_VK_WIN_OEM_FJ_JISHO","DOM_VK_WIN_OEM_FJ_MASSHOU","DOM_VK_WIN_OEM_FJ_TOUROKU","DOM_VK_WIN_OEM_FJ_LOYA","DOM_VK_WIN_OEM_FJ_ROYA","DOM_VK_CIRCUMFLEX","DOM_VK_EXCLAMATION","DOM_VK_DOUBLE_QUOTE","DOM_VK_HASH","DOM_VK_DOLLAR","DOM_VK_PERCENT","DOM_VK_AMPERSAND","DOM_VK_UNDERSCORE","DOM_VK_OPEN_PAREN","DOM_VK_CLOSE_PAREN","DOM_VK_ASTERISK","DOM_VK_PLUS","DOM_VK_PIPE","DOM_VK_HYPHEN_MINUS","DOM_VK_OPEN_CURLY_BRACKET","DOM_VK_CLOSE_CURLY_BRACKET","DOM_VK_TILDE","DOM_VK_VOLUME_MUTE","DOM_VK_VOLUME_DOWN","DOM_VK_VOLUME_UP","DOM_VK_COMMA","DOM_VK_PERIOD","DOM_VK_SLASH","DOM_VK_BACK_QUOTE","DOM_VK_OPEN_BRACKET","DOM_VK_BACK_SLASH","DOM_VK_CLOSE_BRACKET","DOM_VK_QUOTE","DOM_VK_META","DOM_VK_ALTGR","DOM_VK_WIN_ICO_HELP","DOM_VK_WIN_ICO_00","DOM_VK_PROCESSKEY","DOM_VK_WIN_ICO_CLEAR","DOM_VK_WIN_OEM_RESET","DOM_VK_WIN_OEM_JUMP","DOM_VK_WIN_OEM_PA1","DOM_VK_WIN_OEM_PA2","DOM_VK_WIN_OEM_PA3","DOM_VK_WIN_OEM_WSCTRL","DOM_VK_WIN_OEM_CUSEL","DOM_VK_WIN_OEM_ATTN","DOM_VK_WIN_OEM_FINISH","DOM_VK_WIN_OEM_COPY","DOM_VK_WIN_OEM_AUTO","DOM_VK_WIN_OEM_ENLW","DOM_VK_WIN_OEM_BACKTAB","DOM_VK_ATTN","DOM_VK_CRSEL","DOM_VK_EXSEL","DOM_VK_EREOF","DOM_VK_PLAY","DOM_VK_ZOOM","DOM_VK_PA1","DOM_VK_WIN_OEM_CLEAR"]],["MIDIConnectionEvent","Event",1,[["port","g",null]],[]],["MIDIMessageEvent","Event",1,[["data","g",["O"]]],[]],["MediaEncryptedEvent","Event",1,[["initDataType","g",""],["initData","g",null]],[]],["MediaKeyMessageEvent","Event",2,[["messageType","g",["?"]],["message","g",["?"]]],[]],["MediaQueryListEvent","Event",1,[["media","g",""],["matches","g",false]],[]],["MediaRecorderErrorEvent","Event",2,[["error","g",["?"]]],[]],["MediaStreamEvent","Event",1,[["stream","g",null]],[]],["MediaStreamTrackEvent","Event",2,[["track","g",["?"]]],[]],["MessageEvent","Event",1,[["initMessageEvent","f",1],["data","g",null],["origin","g",""],["lastEventId","g",""],["source","g",null],["ports","g",["A"]]],[]],["MouseScrollEvent","MouseEvent",0,[["initMouseScrollEvent","f",1],["axis","g",["?"]],["HORIZONTAL_AXIS","v",1],["VERTICAL_AXIS","v",2]],["HORIZONTAL_AXIS","VERTICAL_AXIS"]],["NavigateEvent","Event",2,[["intercept","f",0],["scroll","f",0],["navigationType","g",["?"]],["destination","g",["?"]],["canIntercept","g",["?"]],["userInitiated","g",["?"]],["hashChange","g",["?"]],["signal","g",["?"]],["formData","g",["?"]],["downloadRequest","g",["?"]],["info","g",["?"]],["hasUAVisualTransition","g",["?"]],["sourceElement","g",["?"]]],[]],["NavigationCurrentEntryChangeEvent","Event",2,[["navigationType","g",["?"]],["from","g",["?"]]],[]],["OfflineAudioCompletionEvent","Event",2,[["renderedBuffer","g",["?"]]],[]],["PageRevealEvent","Event",1,[["viewTransition","g",null]],[]],["PageSwapEvent","Event",1,[["activation","g",null],["viewTransition","g",null]],[]],["PageTransitionEvent","Event",1,[["persisted","g",false]],[]],["PictureInPictureEvent","Event",2,[["pictureInPictureWindow","g",["?"]]],[]],["PointerEvent","MouseEvent",1,[["getCoalescedEvents","f",0],["getPredictedEvents","f",0],["pointerId","g",0],["width","g",1],["height","g",1],["pressure","g",0],["tangentialPressure","g",0],["tiltX","g",0],["tiltY","g",0],["twist","g",0],["altitudeAngle","g",1.5707963267948966],["azimuthAngle","g",0],["pointerType","g",""],["isPrimary","g",false],["persistentDeviceId","g",0]],[]],["PopStateEvent","Event",1,[["state","g",null],["hasUAVisualTransition","g",false]],[]],["PopupBlockedEvent","Event",1,[["requestingWindow","g",null],["popupWindowURI","g",null],["popupWindowName","g",""],["popupWindowFeatures","g",""]],[]],["ProgressEvent","Event",1,[["lengthComputable","g",false],["loaded","g",0],["total","g",0]],[]],["PromiseRejectionEvent","Event",2,[["promise","g",["?"]],["reason","g",["?"]]],[]],["RTCDTMFToneChangeEvent","Event",1,[["tone","g",""]],[]],["RTCDataChannelEvent","Event",2,[["channel","g",["?"]]],[]],["RTCErrorEvent","Event",2,[["error","g",["?"]]],[]],["RTCPeerConnectionIceErrorEvent","Event",2,[["address","g",["?"]],["port","g",["?"]],["url","g",["?"]],["errorCode","g",["?"]],["errorText","g",["?"]]],[]],["RTCPeerConnectionIceEvent","Event",1,[["candidate","g",null]],[]],["RTCTrackEvent","Event",2,[["receiver","g",["?"]],["track","g",["?"]],["streams","g",["?"]],["transceiver","g",["?"]]],[]],["ScrollAreaEvent","UIEvent",0,[["initScrollAreaEvent","f",1],["x","g",["?"]],["y","g",["?"]],["width","g",["?"]],["height","g",["?"]]],[]],["SecurityPolicyViolationEvent","Event",1,[["documentURI","g",""],["referrer","g",""],["blockedURI","g",""],["violatedDirective","g",""],["effectiveDirective","g",""],["originalPolicy","g",""],["sourceFile","g",""],["sample","g",""],["disposition","g","enforce"],["statusCode","g",0],["lineNumber","g",0],["columnNumber","g",0]],[]],["SpeechRecognitionErrorEvent","Event",2,[["error","g",["?"]],["message","g",["?"]]],[]],["SpeechRecognitionEvent","Event",2,[["resultIndex","g",["?"]],["results","g",["?"]],["interpretation","g",["?"]],["emma","g",["?"]]],[]],["SpeechSynthesisEvent","Event",2,[["utterance","g",["?"]],["charIndex","g",["?"]],["charLength","g",["?"]],["elapsedTime","g",["?"]],["name","g",["?"]]],[]],["SpeechSynthesisErrorEvent","SpeechSynthesisEvent",2,[["error","g",["?"]]],[]],["StorageEvent","Event",1,[["initStorageEvent","f",1],["key","g",null],["oldValue","g",null],["newValue","g",null],["url","g",""],["storageArea","g",null]],[]],["SubmitEvent","Event",1,[["submitter","g",null]],[]],["TaskPriorityChangeEvent","Event",2,[["previousPriority","g",["?"]]],[]],["TextEvent","UIEvent",0,[["initTextEvent","f",1],["data","g",["?"]]],[]],["TimeEvent","Event",0,[["initTimeEvent","f",1],["detail","g",["?"]],["view","g",["?"]]],[]],["ToggleEvent","Event",1,[["oldState","g",""],["newState","g",""],["source","g",null]],[]],["TrackEvent","Event",1,[["track","g",null]],[]],["TransitionEvent","Event",1,[["propertyName","g",""],["elapsedTime","g",0],["pseudoElement","g",""],["animation","g",null]],[]],["WebGLContextEvent","Event",1,[["statusMessage","g",""]],[]],["WheelEvent","MouseEvent",1,[["wheelDeltaX","g",0],["wheelDeltaY","g",0],["wheelDelta","g",0],["deltaX","g",0],["deltaY","g",0],["deltaZ","g",0],["deltaMode","g",0],["DOM_DELTA_PIXEL","v",0],["DOM_DELTA_LINE","v",1],["DOM_DELTA_PAGE","v",2]],["DOM_DELTA_PIXEL","DOM_DELTA_LINE","DOM_DELTA_PAGE"]]];
  const CREATE_EVENT = {"beforeunloadevent":"BeforeUnloadEvent","compositionevent":"CompositionEvent","customevent":"CustomEvent","devicemotionevent":"DeviceMotionEvent","deviceorientationevent":"DeviceOrientationEvent","dragevent":"DragEvent","event":"Event","events":"Event","focusevent":"FocusEvent","hashchangeevent":"HashChangeEvent","htmlevents":"Event","keyboardevent":"KeyboardEvent","messageevent":"MessageEvent","mouseevent":"MouseEvent","mouseevents":"MouseEvent","storageevent":"StorageEvent","svgevents":"Event","textevent":"TextEvent","uievent":"UIEvent","uievents":"UIEvent"};
  // Events. State lives in hidden own properties (__rc_*, which no key
  // listing shows); pages see what Firefox shows: an own isTrusted and
  // everything else as prototype members.
  const EVENTS = {};
  const EVENT_SPEC = new Map();
  const EVENT_PROTO = new WeakMap();
  let EVENT_INTERNAL = false; // set while the browser makes an event a page can't construct
  const evFail = (what, iface) => new TypeError("'" + what + "' called on an object that does not implement interface " + iface + ".");
  const evIs = (o, iface) => {
    if (o === null || typeof o !== "object" || !Object.prototype.hasOwnProperty.call(o, "__rc_k")) return false;
    for (let n = o.__rc_k; n; n = EVENT_SPEC.get(n).parent) if (n === iface) return true;
    return false;
  };
  const isTrustedGetter = { get isTrusted() { if (!evIs(this, "Event")) throw evFail("get isTrusted", "Event"); return this.__rc_trusted; } };
  const IS_TRUSTED = Object.getOwnPropertyDescriptor(isTrustedGetter, "isTrusted").get;
  const evDict = (o) => o.__rc_d;
  function evInitBase(e, type, bubbles, cancelable) {
    if (e.__rc_disp) return false;
    e.__rc_init = true; e.__rc_stop = false; e.__rc_stopNow = false; e.__rc_dp = false; e.__rc_trusted = false; e.__rc_target = null;
    e.__rc_type = String(type); e.__rc_bubbles = !!bubbles; e.__rc_cancelable = !!cancelable;
    return true;
  }
  // Coerces an init-dictionary value like the member's Firefox default.
  function evCoerce(def, v) {
    if (typeof def === "number") return Number(v);
    if (typeof def === "boolean") return !!v;
    if (typeof def === "string") return String(v);
    return v === undefined ? null : v;
  }
  function evDefault(e, k, def) {
    if (Array.isArray(def)) {
      if (def[0] === "W") return e.__rc_trusted ? G : null;
      if (def[0] === "A") { const a = Object.freeze([]); evDict(e)[k] = a; return a; }
      if (def[0] === "U") return undefined;
      return null;
    }
    return def;
  }
  // Members whose value is derived rather than stored.
  const EVENT_COMPUTED = {
    type: e => e.__rc_type, target: e => e.__rc_target, srcElement: e => e.__rc_target,
    currentTarget: e => e.__rc_ct, eventPhase: e => e.__rc_phase, bubbles: e => e.__rc_bubbles,
    cancelable: e => e.__rc_cancelable, returnValue: e => !e.__rc_dp, defaultPrevented: e => e.__rc_dp,
    composed: e => e.__rc_composed, timeStamp: e => e.__rc_ts, cancelBubble: e => e.__rc_stop,
    originalTarget: e => e.__rc_target, explicitOriginalTarget: e => e.__rc_target,
    x: e => evGet(e, "clientX"), y: e => evGet(e, "clientY"),
    pageX: e => "pageX" in evDict(e) ? evDict(e).pageX : evGet(e, "clientX") + (e.__rc_trusted ? G.scrollX : 0),
    pageY: e => "pageY" in evDict(e) ? evDict(e).pageY : evGet(e, "clientY") + (e.__rc_trusted ? G.scrollY : 0),
    offsetX: e => evOffset(e, "clientX", "left"), offsetY: e => evOffset(e, "clientY", "top"),
    which: e => {
      const d = evDict(e);
      if (evIs(e, "MouseEvent")) return evGet(e, "button") + 1;
      if ("which" in d) return d.which;
      if (evIs(e, "KeyboardEvent") && e.__rc_trusted) return e.__rc_type === "keypress" ? (evGet(e, "charCode") || evGet(e, "keyCode")) : evGet(e, "keyCode");
      return 0;
    },
  };
  function evOffset(e, k, side) {
    const d = evDict(e);
    if (("offset" + k.slice(-1)) in d) return d["offset" + k.slice(-1)];
    const c = evGet(e, k), t = e.__rc_target;
    if (t && t.getBoundingClientRect) { try { return c - t.getBoundingClientRect()[side]; } catch (err) {} }
    return c;
  }
  function evGet(e, k) {
    const d = evDict(e);
    if (k in d) return d[k];
    const def = EVENT_SPEC.get(e.__rc_k).defaults.get(k);
    return evDefault(e, k, def);
  }
  const EVENT_SETTERS = {
    returnValue(e, v) { if (!v && e.__rc_cancelable) e.__rc_dp = true; },
    cancelBubble(e, v) { if (v) e.__rc_stop = true; },
  };
  // init*Event(type, bubbles, cancelable, ...rest): names of the rest.
  const EVENT_INITS = {
    initUIEvent: ["view", "detail"],
    initMouseEvent: ["view", "detail", "screenX", "screenY", "clientX", "clientY", "ctrlKey", "altKey", "shiftKey", "metaKey", "button", "relatedTarget"],
    initNSMouseEvent: ["view", "detail", "screenX", "screenY", "clientX", "clientY", "ctrlKey", "altKey", "shiftKey", "metaKey", "button", "relatedTarget", "mozPressure", "mozInputSource"],
    initKeyboardEvent: ["view", "key", "location", "ctrlKey", "altKey", "shiftKey", "metaKey"],
    initKeyEvent: ["view", "ctrlKey", "altKey", "shiftKey", "metaKey", "keyCode", "charCode"],
    initCustomEvent: ["detail"],
    initMessageEvent: ["data", "origin", "lastEventId", "source", "ports"],
    initCompositionEvent: ["view", "data", "locale"],
    initTextEvent: ["view", "data"],
    initStorageEvent: ["key", "oldValue", "newValue", "url", "storageArea"],
    initDragEvent: ["view", "detail", "screenX", "screenY", "clientX", "clientY", "ctrlKey", "altKey", "shiftKey", "metaKey", "button", "relatedTarget", "dataTransfer"],
    initHashChangeEvent: ["oldURL", "newURL"],
    initPopupBlockedEvent: ["requestingWindow", "popupWindowURI", "popupWindowFeatures", "popupWindowName"],
  };
  const MODIFIERS = { Alt: "altKey", Control: "ctrlKey", Shift: "shiftKey", Meta: "metaKey" };
  const EVENT_METHODS = {
    composedPath() { return this.__rc_path ? this.__rc_path.slice() : []; },
    stopPropagation() { this.__rc_stop = true; },
    stopImmediatePropagation() { this.__rc_stop = true; this.__rc_stopNow = true; },
    preventDefault() { if (this.__rc_cancelable && !this.__rc_passive) this.__rc_dp = true; },
    initEvent(type, bubbles, cancelable) {
      if (arguments.length < 1) throw new TypeError("Event.initEvent: At least 1 argument required, but only 0 passed");
      evInitBase(this, type, bubbles, cancelable);
    },
    getModifierState(k) { const p = MODIFIERS[String(k)]; return p ? !!evGet(this, p) : false; },
    getCoalescedEvents() { return []; },
    getPredictedEvents() { return []; },
  };
  for (const [name, parent, ctorArgs, members, statics] of EVENT_TABLE) {
    const spec = { name, parent: parent || null, ctorArgs, defaults: new Map(parent ? EVENT_SPEC.get(parent).defaults : []), members };
    for (const [k, kind, x] of members) if (kind === "g" || kind === "gs") spec.defaults.set(k, x);
    EVENT_SPEC.set(name, spec);
    const Parent = parent ? EVENTS[parent] : null;
    let C;
    if (!Parent) {
      C = class Event {
        constructor(type, init) {
          // The nearest browser-made class (pages may subclass).
          let k = null;
          for (let p = new.target.prototype; p && !k; p = Object.getPrototypeOf(p)) k = EVENT_PROTO.get(p) || null;
          const s = EVENT_SPEC.get(k);
          if (!EVENT_INTERNAL) {
            if (s.ctorArgs === 0) throw new TypeError("Illegal constructor.");
            if (arguments.length < s.ctorArgs)
              throw new TypeError(k + " constructor: At least " + s.ctorArgs + " argument" + (s.ctorArgs > 1 ? "s" : "") + " required, but only " + arguments.length + " passed");
          }
          if (init !== undefined && init !== null && typeof init !== "object" && typeof init !== "function")
            throw new TypeError(k + " constructor: Value can't be converted to a dictionary.");
          Object.defineProperty(this, "isTrusted", { get: IS_TRUSTED, enumerable: true, configurable: false });
          this.__rc_k = k;
          this.__rc_d = {};
          this.__rc_ct = null; this.__rc_phase = 0; this.__rc_disp = false; this.__rc_path = null; this.__rc_passive = false;
          this.__rc_ts = H.now();
          init = init || {};
          evInitBase(this, type === undefined && EVENT_INTERNAL ? "" : type, init.bubbles, init.cancelable);
          this.__rc_composed = !!init.composed;
          if (EVENT_INTERNAL && type === undefined) this.__rc_init = false;
          // Members of the class chain that the init dictionary sets.
          for (let n = k; n !== "Event"; n = EVENT_SPEC.get(n).parent) {
            for (const [m, kind, def] of EVENT_SPEC.get(n).members) {
              if ((kind === "g" || kind === "gs") && !(m in EVENT_COMPUTED && m !== "which") && init[m] !== undefined) this.__rc_d[m] = evCoerce(def, init[m]);
            }
          }
          if (init.pageX !== undefined) this.__rc_d.pageX = Number(init.pageX);
          if (init.pageY !== undefined) this.__rc_d.pageY = Number(init.pageY);
          if (init.offsetX !== undefined) this.__rc_d.offsetX = Number(init.offsetX);
          if (init.offsetY !== undefined) this.__rc_d.offsetY = Number(init.offsetY);
        }
      };
    } else {
      C = { [name]: class extends Parent {} }[name];
    }
    Object.defineProperty(C, "name", { value: name, configurable: true });
    Object.defineProperty(C, "length", { value: ctorArgs === 0 ? 0 : Math.max(1, ctorArgs), configurable: true });
    const P = C.prototype;
    delete P.constructor;
    for (const [k, kind, x] of members) {
      if (kind === "v") { Object.defineProperty(P, k, { value: x, enumerable: true }); continue; }
      if (kind === "f") {
        let f = EVENT_METHODS[k];
        if (!f && EVENT_INITS[k]) {
          const names = EVENT_INITS[k];
          f = function (type, bubbles, cancelable, ...rest) {
            if (!evIs(this, name)) throw evFail(k, name);
            if (arguments.length < 1) throw new TypeError(name + "." + k + ": At least 1 argument required, but only 0 passed");
            if (!evInitBase(this, type, bubbles, cancelable)) return;
            const s = EVENT_SPEC.get(this.__rc_k).defaults;
            names.forEach((m, i) => { if (s.has(m)) this.__rc_d[m] = evCoerce(s.get(m), rest[i] === undefined && typeof s.get(m) !== "object" ? s.get(m) : rest[i]); });
          };
        }
        const impl = f || function () {};
        const g = { [k](...a) { if (!evIs(this, name)) throw evFail(k, name); return impl.apply(this, a); } }[k];
        Object.defineProperty(g, "length", { value: x, configurable: true });
        Object.defineProperty(P, k, { value: g, writable: true, enumerable: true, configurable: true });
        continue;
      }
      const get = { get [k]() { if (!evIs(this, name)) throw evFail("get " + k, name); return k in EVENT_COMPUTED ? EVENT_COMPUTED[k](this) : evGet(this, k); } };
      const d = { get: Object.getOwnPropertyDescriptor(get, k).get, enumerable: true, configurable: true };
      if (kind === "gs") {
        const set = { set [k](v) { if (!evIs(this, name)) throw evFail("set " + k, name); if (EVENT_SETTERS[k]) EVENT_SETTERS[k](this, v); else this.__rc_d[k] = v; } };
        d.set = Object.getOwnPropertyDescriptor(set, k).set;
      }
      Object.defineProperty(P, k, d);
    }
    Object.defineProperty(P, "constructor", { value: C, writable: true, enumerable: false, configurable: true });
    for (const k of statics) { const m = members.find(x => x[0] === k); if (m) Object.defineProperty(C, k, { value: m[2], enumerable: true }); }
    EVENT_PROTO.set(P, name);
    EVENTS[name] = C;
  }
  // An event the page cannot construct itself (createEvent, BeforeUnloadEvent).
  function makeEvent(name, type, init) {
    EVENT_INTERNAL = true;
    try { return new EVENTS[name](type, init); } finally { EVENT_INTERNAL = false; }
  }
  const { Event, CustomEvent, UIEvent, MouseEvent, PointerEvent, KeyboardEvent, FocusEvent, InputEvent, ErrorEvent, MessageEvent,
    PopStateEvent, ProgressEvent, HashChangeEvent, PageTransitionEvent, StorageEvent, PromiseRejectionEvent, WheelEvent } = EVENTS;

  const LISTENERS = new WeakMap();
  function focusTo(el) {
    const o = DOC.__rc_focus;
    if (o === el) return;
    DOC.__rc_focus = el;
    if (o) { o.dispatchEvent(new FocusEvent("blur", { relatedTarget: el })); o.dispatchEvent(new FocusEvent("focusout", { bubbles: true, relatedTarget: el })); }
    if (el) { el.dispatchEvent(new FocusEvent("focus", { relatedTarget: o })); el.dispatchEvent(new FocusEvent("focusin", { bubbles: true, relatedTarget: o })); }
  }
  const recv = t => (t === undefined || t === null || (typeof t !== "object" && typeof t !== "function")) ? G : t;
  // Event parents of targets outside the DOM tree.
  const EVENT_PARENT = new WeakMap();
  class EventTarget {
    addEventListener(type, cb, opts) {
      if (!cb) return;
      if (recv(this) !== this) return EventTarget.prototype.addEventListener.call(G, type, cb, opts);
      let m = LISTENERS.get(this); if (!m) { m = new Map(); LISTENERS.set(this, m); }
      let l = m.get(type); if (!l) { l = []; m.set(type, l); }
      const capture = typeof opts === "boolean" ? opts : !!(opts && opts.capture);
      if (l.some(e => e.cb === cb && e.capture === capture)) return;
      const entry = { cb, capture, once: !!(opts && opts.once) };
      l.push(entry);
      if (opts && opts.signal && opts.signal.addEventListener) opts.signal.addEventListener("abort", () => this.removeEventListener(type, cb, opts));
    }
    removeEventListener(type, cb, opts) {
      if (recv(this) !== this) return EventTarget.prototype.removeEventListener.call(G, type, cb, opts);
      const m = LISTENERS.get(this); if (!m) return;
      const l = m.get(type); if (!l) return;
      const capture = typeof opts === "boolean" ? opts : !!(opts && opts.capture);
      const i = l.findIndex(e => e.cb === cb && e.capture === capture);
      if (i >= 0) l.splice(i, 1);
    }
    dispatchEvent(ev) {
      if (recv(this) !== this) return EventTarget.prototype.dispatchEvent.call(G, ev);
      if (!evIs(ev, "Event")) throw new TypeError("EventTarget.dispatchEvent: Argument 1 does not implement interface Event.");
      if (ev.__rc_disp || !ev.__rc_init) throw new DOMException("An attempt was made to use an object that is not, or is no longer, usable", "InvalidStateError");
      ev.__rc_disp = true;
      ev.__rc_stop = false; ev.__rc_stopNow = false;
      ev.__rc_target = this;
      const path = [];
      // Shadow DOM: a slotted node's parent is its slot; a shadow root's is
      // its host for composed events (UI events are). Listeners outside a
      // shadow tree see the host as the target (retargeting).
      const composed = ev.composed || evIs(ev, "UIEvent") || ev.type === "input" || ev.type === "beforeinput";
      const up = x => {
        if (shadowUsed() && x.__rc_id !== undefined) {
          const sl = H.assignedSlot(x.__rc_id);
          if (sl >= 0) return wrap(sl);
          if (x instanceof ShadowRoot) return composed ? x.host : null;
        }
        // The load of an image or script is not that of the window (DOM §4.5).
        return x.parentNode || (x === DOC ? (ev.type === "load" ? null : G) : EVENT_PARENT.get(x) || null);
      };
      const targets = [];
      let t = this;
      let n = up(this);
      let prev = this;
      while (n) {
        if (prev instanceof ShadowRoot && n === prev.host && t.getRootNode && t.getRootNode() === prev) t = n;
        path.push(n); targets.push(t);
        prev = n; n = up(n);
      }
      ev.__rc_path = [this, ...path];
      // Activation behaviour (HTML §2.4 "dispatch", legacy-pre-activation):
      // checkboxes and radios change before listeners run and change back
      // if the click is cancelled.
      let act = null, undo = null;
      if (ev.type === "click" && evIs(ev, "MouseEvent")) {
        for (const n of ev.__rc_bubbles ? ev.__rc_path : [this]) {
          if (n && n.nodeType === 1 && hasActivation(n)) { act = n; break; }
        }
        if (act) undo = preActivate(act);
      }
      ev.__rc_phase = 1;
      for (let i = path.length - 1; i >= 0 && !ev.__rc_stop; i--) { ev.__rc_target = targets[i]; invoke(path[i], ev, true); }
      ev.__rc_phase = 2;
      ev.__rc_target = this;
      if (!ev.__rc_stop) invoke(this, ev, true, true);
      if (!ev.__rc_stop) invoke(this, ev, false, true);
      if (ev.__rc_bubbles) { ev.__rc_phase = 3; for (let i = 0; i < path.length && !ev.__rc_stop; i++) { ev.__rc_target = targets[i]; invoke(path[i], ev, false); } }
      if (targets.length) ev.__rc_target = targets[targets.length - 1];
      ev.__rc_phase = 0; ev.__rc_ct = null; ev.__rc_path = null; ev.__rc_disp = false;
      if (act) {
        if (ev.defaultPrevented) { if (undo) undo(); }
        else activate(act, ev, this, !!undo);
      }
      return !ev.defaultPrevented;
    }
  }
  function isDisabledControl(n) { return n.hasAttribute("disabled") && /^(INPUT|BUTTON|SELECT|TEXTAREA)$/.test(n.tagName); }
  function hasActivation(n) {
    switch (n.localName) {
      case "input": return !isDisabledControl(n) && /^(checkbox|radio|submit|reset|image|button|file)$/.test(n.type);
      case "button": return !isDisabledControl(n);
      case "label": return true;
      case "a": case "area": return n.hasAttribute("href");
      case "summary": return n.parentNode && n.parentNode.localName === "details";
    }
    return false;
  }
  function radioGroup(r) {
    const name = r.getAttribute("name");
    if (!name || !r.isConnected) return [r];
    const scope = r.form || r.getRootNode();
    return [...scope.querySelectorAll("input[type=radio]")].filter(o => o.getAttribute("name") === name && o.form === r.form);
  }
  function preActivate(n) {
    if (n.localName !== "input") return null;
    if (n.type === "checkbox") { const was = n.checked; n.checked = !was; return () => { n.checked = was; }; }
    if (n.type === "radio") {
      const prev = radioGroup(n).find(o => o.checked) || null;
      n.checked = true;
      return () => { n.checked = false; if (prev) prev.checked = true; };
    }
    return null;
  }
  function fireChange(n) {
    n.dispatchEvent(new Event("input", { bubbles: true, composed: true }));
    n.dispatchEvent(new Event("change", { bubbles: true }));
  }
  function activate(n, ev, target, changed) {
    switch (n.localName) {
      case "input":
        if (n.type === "checkbox" || n.type === "radio") { if (changed) fireChange(n); return; }
        if (n.type === "file") { H.pickFiles(n.__rc_id); return; }
        break;
      case "label": {
        const c = n.control;
        // Clicks on the control itself, or on other interactive content in
        // the label, are not forwarded.
        if (!c || c === target || (c.contains && c.contains(target))) return;
        for (let x = target; x && x !== n; x = x.parentNode) if (x.nodeType === 1 && /^(A|BUTTON|INPUT|SELECT|TEXTAREA)$/.test(x.tagName)) return;
        if (isDisabledControl(c)) return;
        if (/^(checkbox|radio|submit|reset|button|image|file)$/.test(c.type) || c.localName === "button") c.click(); else c.focus();
        return;
      }
      case "summary": {
        const d = n.parentNode;
        if (d.hasAttribute("open")) d.removeAttribute("open"); else d.setAttribute("open", "");
        d.dispatchEvent(new Event("toggle"));
        return;
      }
    }
    // Popover and command invokers (popovertarget, commandfor).
    if ((n.localName === "button" || (n.localName === "input" && /^(button|submit|reset|image)$/.test(n.type))) && invokeCommand(n)) return;
    // Submitting a method=dialog form closes its dialog with the button's value.
    {
      const ty0 = (n.getAttribute("type") || (n.localName === "button" ? "submit" : "")).toLowerCase();
      const f0 = (ty0 === "submit" || ty0 === "image") && n.form;
      const m0 = f0 && (n.getAttribute("formmethod") || f0.getAttribute("method") || "").toLowerCase();
      if (m0 === "dialog") {
        if (f0.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }))) {
          const d = f0.closest("dialog");
          if (d) d.close(n.value || undefined);
        }
        return;
      }
    }
    // Links and submit buttons: a real click is handled by the browser
    // after this dispatch; script-made clicks are handled here.
    if (ev.__rc_trusted) return;
    if (n.localName === "a" || n.localName === "area") {
      const h = n.href;
      if (/^javascript:/i.test(h)) return;
      if (h && n.hasAttribute("download") && H.download(h, n.getAttribute("download"))) return;
      if (h) { const t = (n.getAttribute("target") || "").toLowerCase(); if (t === "_blank") G.open(h); else G.location.assign(h); }
      return;
    }
    const ty = (n.getAttribute("type") || (n.localName === "button" ? "submit" : "")).toLowerCase();
    const f = n.form;
    if (!f) return;
    if (ty === "submit" || ty === "image") f.requestSubmit(n);
    else if (ty === "reset") f.reset();
  }
  let CURRENT_EVENT;
  function invoke(target, ev, capture, atTarget) {
    ev.__rc_ct = target;
    const outer = CURRENT_EVENT;
    CURRENT_EVENT = ev;
    try { invokeListeners(target, ev, capture, atTarget); } finally { CURRENT_EVENT = outer; }
  }
  function invokeListeners(target, ev, capture, atTarget) {
    const m = LISTENERS.get(target);
    const l = m && m.get(ev.type);
    if (l) {
      for (const e of l.slice()) {
        if (!atTarget && e.capture !== capture) continue;
        if (atTarget && e.capture !== capture) continue;
        if (e.once) target.removeEventListener(ev.type, e.cb, e.capture);
        try {
          if (typeof e.cb === "function") e.cb.call(target, ev); else if (e.cb && e.cb.handleEvent) e.cb.handleEvent(ev);
        } catch (err) { reportError(err); }
        if (ev.__rc_stopNow) break;
      }
    }
    // on<event> handler properties and attributes.
    if (!capture || atTarget) {
      let h = target["on" + ev.type];
      if (h == null) {
        if (target === G) h = WINDOW_FORWARDED.has(ev.type) && DOC.body ? attrHandler(DOC.body, ev.type) : null;
        else if (target.nodeType === 1 && !(WINDOW_FORWARDED.has(ev.type) && (target.localName === "body" || target.localName === "frameset"))) h = attrHandler(target, ev.type);
      }
      if (typeof h === "function" && !(capture && atTarget)) {
        try { if (h.call(target, ev) === false) ev.preventDefault(); } catch (err) { reportError(err); }
      }
    }
  }
  // Event handler content attributes (onclick="..."), compiled on first
  // use with the legacy scope chain document → form → element, and
  // recompiled when the attribute changes. <body>/<frameset> handlers for
  // window events (onload...) belong to the window.
  const WINDOW_FORWARDED = new Set(["load", "unload", "beforeunload", "pageshow", "pagehide", "hashchange", "popstate",
    "message", "messageerror", "online", "offline", "storage", "resize", "scroll", "error", "focus", "blur", "languagechange", "afterprint", "beforeprint"]);
  const ATTR_HANDLERS = new WeakMap();
  function attrHandler(el, type) {
    if (!el || !el.hasAttribute || !el.hasAttribute("on" + type)) return null;
    const src = el.getAttribute("on" + type);
    let m = ATTR_HANDLERS.get(el);
    if (!m) { m = new Map(); ATTR_HANDLERS.set(el, m); }
    const c = m.get(type);
    if (c && c.src === src) return c.fn;
    let fn = null;
    if (H.cspHandler(el.__rc_id, src)) try {
      const form = el.form || null;
      H.hookNamedAccess();
      fn = new Function("__doc", "__form", "__el",
        "return function on" + type + "(event) { with (__doc) { with (__form || {}) { with (__el) {\n" + src + "\n} } } };")(DOC, form, el);
    } catch (e) { reportError(e); }
    m.set(type, { src, fn });
    return fn;
  }
  // offsetLeft/offsetTop: from the offsetParent's padding edge, as laid
  // out (scrolling of the containers in between does not count).
  function offsetPos(el) {
    const r = H.rect(el.__rc_id);
    let x = r[0], y = r[1];
    const op = el.offsetParent;
    const stop = op ? op.parentElement : null;
    for (let p = el.parentElement; p && p !== stop; p = p.parentElement) {
      if (p === DOC.documentElement) break;
      const i = H.scrollInfo(p.__rc_id);
      if (i[0] || i[1]) { x += i[0]; y += i[1]; }
    }
    if (op && op !== DOC.body) {
      const o = H.rect(op.__rc_id), cs = getComputedStyle(op);
      x -= o[0] + (parseFloat(cs.borderLeftWidth) || 0);
      y -= o[1] + (parseFloat(cs.borderTopWidth) || 0);
    }
    return [x, y];
  }
  let REPORTING = false;
  function reportError(err) {
    // Scripts hear of it first, and may say it is dealt with.
    if (!REPORTING) {
      REPORTING = true;
      try {
        const message = "Uncaught " + String(err), at = /@?\(?([^\s@(]+):(\d+):(\d+)\)?$/m.exec((err && err.stack) || "") || [];
        const ev = new ErrorEvent("error", { message, error: err, filename: at[1] || "", lineno: +at[2] || 0, colno: +at[3] || 0, cancelable: true });
        ev.__rc_trusted = true;
        const h = G.onerror;
        let handled = false;
        // onerror takes the parts, and says so by returning true.
        if (typeof h === "function") { try { handled = h.call(G, message, ev.filename, ev.lineno, ev.colno, err) === true; } catch (e) {} }
        const m = LISTENERS.get(G);
        for (const e of (m && m.get("error") || []).slice()) { try { if (typeof e.cb === "function") e.cb.call(G, ev); else if (e.cb && e.cb.handleEvent) e.cb.handleEvent(ev); } catch (x) {} }
        if (handled || ev.defaultPrevented) return;
        if (H.isWorker) H.workerFailed(String(err) + "\n" + ((err && err.stack) || ""));
      } catch (e) {} finally { REPORTING = false; }
    }
    try { H.log(2, "Uncaught " + ((err && err.stack) ? String(err) + "\n" + err.stack : String(err))); } catch (e) {}
  }

  // ---------------------------------------------------------------------
  // Nodes
  // ---------------------------------------------------------------------
  const WRAP = new Map();
  // The document; workers have none, but their events and timers share this code.
  let DOC = null;
  function wrap(id) {
    if (id === null || id === undefined || id < 0) return null;
    let w = WRAP.get(id);
    if (w) return w;
    const t = H.nodeType(id);
    if (t === 9) return DOC;
    if (t === 1) {
      const name = H.nodeName(id);
      const def = CE.get(name);
      // A defined element that was never upgraded (parsed into a detached
      // tree, or into template contents) stays a plain element until it is
      // connected, as in browsers.
      if (def && H.connected(id)) return upgrade(id, def);
      const C = H.isSvg(id) ? SVG_ELEMENT_CLASSES[name] || SVGElement : ELEMENT_CLASSES[name] || HTMLElement;
      w = Object.create(C.prototype);
    } else if (t === 3) w = Object.create(Text.prototype);
    else if (t === 8) w = Object.create(Comment.prototype);
    else if (t === 11) w = Object.create((H.shadowHost(id) >= 0 ? ShadowRoot : DocumentFragment).prototype);
    else w = Object.create(Node.prototype);
    w.__rc_id = id;
    WRAP.set(id, w);
    return w;
  }
  const idOf = n => (n && n.__rc_id !== undefined ? n.__rc_id : -1);
  function changed(kind, target, extra) { queueMutation(kind, target, extra); }

  class NodeList extends Array {
    item(i) { return this[i] || null; }
  }
  const list = ids => { const l = new NodeList(); for (const i of ids) l.push(wrap(i)); return l; };

  function toNode(x) {
    if (x instanceof Node) return x;
    return DOC.createTextNode(String(x));
  }

  class Node extends EventTarget {
    get nodeType() { return H.nodeType(this.__rc_id); }
    get nodeName() { const t = this.nodeType; return t === 1 ? this.tagName : t === 3 ? "#text" : t === 8 ? "#comment" : t === 9 ? "#document" : t === 11 ? "#document-fragment" : ""; }
    get parentNode() { return wrap(H.parent(this.__rc_id)); }
    get parentElement() { const p = this.parentNode; return p && p.nodeType === 1 ? p : null; }
    get childNodes() { return list(H.children(this.__rc_id)); }
    get firstChild() { const c = H.children(this.__rc_id); return c.length ? wrap(c[0]) : null; }
    get lastChild() { const c = H.children(this.__rc_id); return c.length ? wrap(c[c.length - 1]) : null; }
    get nextSibling() { return wrap(H.sibling(this.__rc_id, 1, false)); }
    get previousSibling() { return wrap(H.sibling(this.__rc_id, -1, false)); }
    get ownerDocument() { return DOC; }
    get isConnected() { return H.connected(this.__rc_id); }
    get textContent() { return H.text(this.__rc_id); }
    set textContent(v) {
      const t = this.nodeType;
      // On Text/Comment nodes this replaces the data (DOM §4.4): a
      // characterData mutation, which e.g. Polymer's microtask queue uses.
      if (t === 3 || t === 8) { H.setText(this.__rc_id, v == null ? "" : String(v)); changed("characterData", this); return; }
      const gone = ceChildrenLeaving(this);
      H.setText(this.__rc_id, v == null ? "" : String(v));
      ceLeft(gone);
      changed("childList", this);
    }
    get nodeValue() { const t = this.nodeType; return t === 3 || t === 8 ? H.text(this.__rc_id) : null; }
    set nodeValue(v) { const t = this.nodeType; if (t === 3 || t === 8) { H.setText(this.__rc_id, String(v)); changed("characterData", this); } }
    hasChildNodes() { return H.children(this.__rc_id).length > 0; }
    getRootNode(o) {
      let n = this; while (n.parentNode) n = n.parentNode;
      if (o && o.composed && n instanceof ShadowRoot) return n.host.getRootNode(o);
      return n;
    }
    contains(o) { return !!o && H.contains(this.__rc_id, idOf(o)); }
    appendChild(c) { return this.insertBefore(c, null); }
    insertBefore(c, ref) {
      if (c instanceof DocumentFragment) { for (const k of c.childNodes) this.insertBefore(k, ref); return c; }
      // Moving a node first removes it from where it is (DOM §4.2.3):
      // custom elements in it get disconnectedCallback before
      // connectedCallback, and the old parent gets its mutation record.
      const old = c.parentNode, was = CE.size && old !== null && c.isConnected;
      if (!H.insert(this.__rc_id, idOf(c), ref ? idOf(ref) : -1)) throw new DOMException("Node.insertBefore: Cannot insert node here", "HierarchyRequestError");
      if (was) ceConnected(c, false);
      if (old) changed("childList", old, { removed: c });
      afterInsert(c);
      changed("childList", this, { added: c });
      return c;
    }
    removeChild(c) { const was = CE.size && c.isConnected; H.remove(idOf(c)); if (was) ceConnected(c, false); changed("childList", this, { removed: c }); return c; }
    replaceChild(n, o) { this.insertBefore(n, o); this.removeChild(o); return o; }
    cloneNode(deep) {
      const c = wrap(H.clone(this.__rc_id, !!deep));
      if (deep) cloneTemplateContents(this, c);
      // Defined custom elements in the copy are upgraded before it is
      // returned (template contents live in an inert document: not those).
      if (CLONING_TEMPLATE || isInert(this)) { if (c.nodeType === 11) INERT.add(c); }
      else if (CE.size) ceUpgradeTree(c);
      return c;
    }
    isEqualNode(o) { return !!o && this.nodeType === o.nodeType && (this.outerHTML || this.textContent) === (o.outerHTML || o.textContent); }
    isSameNode(o) { return this === o; }
    compareDocumentPosition(o) { return H.comparePosition(this.__rc_id, idOf(o)); }
    normalize() {}
    get baseURI() { return G.location.href; }
  }
  Node.ELEMENT_NODE = 1; Node.TEXT_NODE = 3; Node.COMMENT_NODE = 8; Node.DOCUMENT_NODE = 9; Node.DOCUMENT_FRAGMENT_NODE = 11;
  Node.DOCUMENT_POSITION_DISCONNECTED = 1; Node.DOCUMENT_POSITION_PRECEDING = 2; Node.DOCUMENT_POSITION_FOLLOWING = 4;
  Node.DOCUMENT_POSITION_CONTAINS = 8; Node.DOCUMENT_POSITION_CONTAINED_BY = 16;

  // ChildNode / ParentNode mixins
  const childMixin = {
    remove() { const p = this.parentNode; if (p) p.removeChild(this); },
    before(...n) { const p = this.parentNode; if (p) for (const x of n) p.insertBefore(toNode(x), this); },
    after(...n) { const p = this.parentNode; if (!p) return; let ref = this.nextSibling; for (const x of n) p.insertBefore(toNode(x), ref); },
    replaceWith(...n) { const p = this.parentNode; if (!p) return; this.before(...n); this.remove(); },
  };
  const parentMixin = {
    get children() { return list(H.children(this.__rc_id).filter(i => H.nodeType(i) === 1)); },
    get childElementCount() { return H.children(this.__rc_id).filter(i => H.nodeType(i) === 1).length; },
    get firstElementChild() { const c = H.children(this.__rc_id).find(i => H.nodeType(i) === 1); return c === undefined ? null : wrap(c); },
    get lastElementChild() { const c = H.children(this.__rc_id).filter(i => H.nodeType(i) === 1); return c.length ? wrap(c[c.length - 1]) : null; },
    append(...n) { for (const x of n) this.appendChild(toNode(x)); },
    prepend(...n) { const f = this.firstChild; for (const x of n) this.insertBefore(toNode(x), f); },
    replaceChildren(...n) { for (const c of Array.from(this.childNodes)) this.removeChild(c); this.append(...n); },
    querySelector(s) { const r = H.query(this.__rc_id, String(s), true); if (r === null) throw new DOMException(qsContext(this, "querySelector") + ": '" + s + "' is not a valid selector", "SyntaxError"); return r.length ? wrap(r[0]) : null; },
    querySelectorAll(s) { const r = H.query(this.__rc_id, String(s), false); if (r === null) throw new DOMException(qsContext(this, "querySelectorAll") + ": '" + s + "' is not a valid selector", "SyntaxError"); return list(r); },
    getElementsByTagName(t) { return list(H.query(this.__rc_id, t === "*" ? "*" : String(t).replace(/[^\w-]/g, ""), false) || []); },
    getElementsByClassName(c) { const sel = String(c).trim().split(/\s+/).filter(Boolean).map(x => "." + CSS.escape(x)).join(""); return sel ? list(H.query(this.__rc_id, sel, false) || []) : new NodeList(); },
  };
  function mixin(C, m) { for (const k of Object.getOwnPropertyNames(m)) Object.defineProperty(C.prototype, k, Object.getOwnPropertyDescriptor(m, k)); }

  class CharacterData extends Node {
    get data() { return H.text(this.__rc_id); }
    set data(v) { H.setText(this.__rc_id, String(v)); changed("characterData", this); }
    get length() { return this.data.length; }
    appendData(s) { this.data += s; }
    get nextElementSibling() { return wrap(H.sibling(this.__rc_id, 1, true)); }
    get previousElementSibling() { return wrap(H.sibling(this.__rc_id, -1, true)); }
  }
  mixin(CharacterData, childMixin);
  class Text extends CharacterData {
    constructor(s) { super(); const t = wrap(H.createText(s === undefined ? "" : String(s))); return t; }
    get wholeText() { return this.data; }
    splitText(o) { const d = this.data; this.data = d.slice(0, o); const t = DOC.createTextNode(d.slice(o)); this.after(t); return t; }
  }
  class Comment extends CharacterData { constructor(s) { super(); return wrap(H.createComment(String(s || ""))); } }
  // Not a node of the tree here, but it answers like one.
  class DocumentType extends Node {
    constructor() { illegal(); }
    get name() { return this.__rc_dt[0]; } get publicId() { return this.__rc_dt[1]; } get systemId() { return this.__rc_dt[2]; }
    get nodeType() { return 10; } get nodeName() { return this.name; } get nodeValue() { return null; } get textContent() { return null; }
    get ownerDocument() { return DOC; } get parentNode() { return this === DOCTYPE ? DOC : null; } get isConnected() { return this === DOCTYPE; }
    get childNodes() { return []; } get firstChild() { return null; } get lastChild() { return null; } get previousSibling() { return null; }
    get nextSibling() { return this === DOCTYPE ? DOC.documentElement : null; } remove() {}
  }
  const newDoctype = (...a) => { const d = Object.create(DocumentType.prototype); hidden(d, "__rc_dt", a); return d; };
  let DOCTYPE = null;
  class DocumentFragment extends Node {
    constructor() { super(); return wrap(H.createFragment()); }
    getElementById(id) { const r = H.query(this.__rc_id, "#" + CSS.escape(String(id)), true); return r && r.length ? wrap(r[0]) : null; }
  }
  mixin(DocumentFragment, parentMixin);
  // A shadow root: a fragment attached to its host (see attachShadow).
  let SHADOW_USED = false;
  const shadowUsed = () => SHADOW_USED || (SHADOW_USED = H.hasShadow());
  const SHADOW_ADOPTED = new Map();
  class ShadowRoot extends DocumentFragment {
    constructor() { throw new TypeError("Illegal constructor."); }
    get host() { return wrap(H.shadowHost(this.__rc_id)); }
    get mode() { return H.shadowMode(this.__rc_id); }
    get delegatesFocus() { return !!(this.__rc_init && this.__rc_init.delegatesFocus); }
    get slotAssignment() { return "named"; }
    get clonable() { return false; }
    get serializable() { return false; }
    get innerHTML() { return H.html(this.__rc_id, false); }
    set innerHTML(v) { const gone = ceChildrenLeaving(this); H.setHTML(this.__rc_id, String(v == null ? "" : v)); ceLeft(gone); afterInsert(this, true); changed("childList", this); }
    getHTML() { return this.innerHTML; }
    setHTMLUnsafe(v) { this.innerHTML = v; }
    get activeElement() {
      const f = DOC.__rc_focus;
      for (let n = f; n; n = n.parentNode || (n instanceof ShadowRoot ? n.host : null)) {
        if (n.parentNode === null && n.getRootNode() === this) return n === this ? null : n;
        if (n.getRootNode() === this) return n;
      }
      return null;
    }
    get styleSheets() { return []; }
    get adoptedStyleSheets() { return SHADOW_ADOPTED.get(this) || []; }
    set adoptedStyleSheets(v) { SHADOW_ADOPTED.set(this, Array.from(v || [])); syncShadowAdopted(this); }
    get fullscreenElement() { return null; }
    get pointerLockElement() { return null; }
    elementFromPoint(x, y) { return DOC.elementFromPoint(x, y); }
    elementsFromPoint(x, y) { return DOC.elementsFromPoint ? DOC.elementsFromPoint(x, y) : []; }
    getSelection() { return G.getSelection ? G.getSelection() : null; }
  }
  function syncShadowAdopted(root) {
    const list = SHADOW_ADOPTED.get(root) || [];
    H.setShadowAdoptedCss(root.__rc_id, list.map(s => s.__rc_rules.join("\n")).join("\n"));
  }

  // --- attributes, classList, dataset, style ---------------------------
  class DOMTokenList {
    constructor(el, attr) { this.__rc_el = el; this.__rc_attr = attr; }
    __rc_get() { return (this.__rc_el.getAttribute(this.__rc_attr) || "").split(/\s+/).filter(Boolean); }
    __rc_set(a) { this.__rc_el.setAttribute(this.__rc_attr, a.join(" ")); }
    get length() { return this.__rc_get().length; }
    get value() { return this.__rc_el.getAttribute(this.__rc_attr) || ""; }
    set value(v) { this.__rc_el.setAttribute(this.__rc_attr, v); }
    item(i) { return this.__rc_get()[i] || null; }
    contains(c) { return this.__rc_get().includes(String(c)); }
    add(...c) { const a = this.__rc_get(); let ch = false; for (const x of c) if (!a.includes(x)) { a.push(x); ch = true; } if (ch || !this.__rc_el.hasAttribute(this.__rc_attr)) this.__rc_set(a); }
    remove(...c) { const a = this.__rc_get(); const b = a.filter(x => !c.includes(x)); if (b.length !== a.length) this.__rc_set(b); }
    toggle(c, force) { const has = this.contains(c); const want = force === undefined ? !has : !!force; if (want && !has) this.add(c); else if (!want && has) this.remove(c); return want; }
    replace(a, b) { const l = this.__rc_get(); const i = l.indexOf(a); if (i < 0) return false; l[i] = b; this.__rc_set(l); return true; }
    supports() { return true; }
    forEach(f, t) { this.__rc_get().forEach(f, t); }
    entries() { return this.__rc_get().entries(); }
    keys() { return this.__rc_get().keys(); }
    values() { return this.__rc_get().values(); }
    [Symbol.iterator]() { return this.__rc_get()[Symbol.iterator](); }
    toString() { return this.value; }
  }
  const camelToKebab = s => s.replace(/[A-Z]/g, m => "-" + m.toLowerCase());
  const kebabToCamel = s => s.replace(/-([a-z])/g, (_, c) => c.toUpperCase());

  // A property's CSS name by the name scripts use; null if there is none.
  const PROP_NAMES = new Map();
  let LONGHANDS = null, SHORTHANDS, ALIASES;
  function propOf(k) {
    if (!LONGHANDS) {
      const [l, s, p, a] = H.cssNames().map(x => x.split(" "));
      LONGHANDS = l; SHORTHANDS = new Set(s); ALIASES = new Set(a);
      for (const n of [...l, ...s, ...p]) { PROP_NAMES.set(n, n); PROP_NAMES.set(kebabToCamel(n), n); if (n[0] === "-") PROP_NAMES.set(kebabToCamel(n.slice(1)), n); }
      for (const n of a) { const w = "-webkit-" + n; for (const x of [w, kebabToCamel(w), kebabToCamel(w.slice(1))]) PROP_NAMES.set(x, n); }
      for (const n of ["appearance", "user-select", "box-sizing"]) for (const x of ["-moz-" + n, kebabToCamel("-moz-" + n)]) PROP_NAMES.set(x, n);
      PROP_NAMES.set("cssFloat", "float");
    }
    const n = PROP_NAMES.get(k);
    return n === undefined ? null : n;
  }
  // As setProperty() takes them: in any case, and not as scripts write them.
  const cssNameOf = p => { p = String(p); if (p.startsWith("--")) return p; p = p.toLowerCase(); return propOf(p); };
  // Split at the semicolons that are not in brackets, quotes or comments.
  function declarationsOf(text) {
    if (!/["'(\\{\[]|\/\*/.test(text)) return text.split(";");
    const out = []; let depth = 0, from = 0, cur = "";
    for (let i = 0; i < text.length; i++) {
      const c = text[i];
      if (c === "\\") i++;
      else if (c === '"' || c === "'") { for (i++; i < text.length && text[i] !== c; i++) if (text[i] === "\\") i++; }
      else if (c === "/" && text[i + 1] === "*") { const e = text.indexOf("*/", i + 2); cur += text.slice(from, i); i = e < 0 ? text.length : e + 1; from = i + 1; }
      else if (c === "(" || c === "[" || c === "{") {
        // An address without quotes may hold anything.
        const u = c === "(" && /url$/i.test(text.slice(Math.max(0, i - 3), i)) && /^\s*[^"'\s]/.test(text.slice(i + 1, i + 40));
        if (u) { for (; i < text.length && text[i] !== ")"; i++) if (text[i] === "\\") i++; } else depth++;
      }
      else if (c === ")" || c === "]" || c === "}") depth = Math.max(0, depth - 1);
      else if (c === ";" && !depth) { out.push(cur + text.slice(from, i)); cur = ""; from = i + 1; }
    }
    out.push(cur + text.slice(from));
    return out;
  }
  // Name → [value, important]
  function parseStyle(text) {
    const out = new Map();
    for (const part of declarationsOf(String(text || ""))) {
      const i = part.indexOf(":");
      if (i < 0) continue;
      const k = cssNameOf(part.slice(0, i).trim());
      if (!k) continue;
      let v = part.slice(i + 1).trim();
      const imp = /\s*!\s*important$/i.test(v);
      if (imp) v = v.replace(/\s*!\s*important$/i, "");
      if (v || k.startsWith("--")) { out.delete(k); out.set(k, [v, imp]); }
    }
    return out;
  }
  const expandDecl = (p, v) => { const l = SHORTHANDS && SHORTHANDS.has(p) ? H.cssExpand(p, v) : [], o = []; for (let i = 0; i < l.length; i += 2) o.push([l[i], l[i + 1]]); return o; };
  const FOUR = /^(margin|padding|inset|border-(width|style|color)|scroll-(margin|padding))$/;
  const sidesOf = p => ["top", "right", "bottom", "left"].map(s => p === "inset" ? s : p.startsWith("border-") ? "border-" + s + p.slice(6) : p + "-" + s);
  class CSSStyleDeclaration {
    constructor(el) { this.__rc_el = el; }
    // What the style attribute says; read again when it is another text.
    __rc_map() {
      const el = this.__rc_el, t = el && H.styleOwned(el.__rc_id) ? el.getAttribute("style") || "" : "";
      if (t !== this.__rc_text) { this.__rc_text = t; this.__rc_decl = parseStyle(t); }
      return this.__rc_decl;
    }
    __rc_save(m) { const el = this.__rc_el; if (!el) return; const s = [...m].map(([k, [v, i]]) => k + ": " + v + (i ? " !important" : "") + ";").join(" "); if (s || el.hasAttribute("style")) el.setAttribute("style", s); if (s) H.styleOwn(el.__rc_id); }
    __rc_find(p) {
      const m = this.__rc_map(), v = m.get(p);
      if (v || !m.size) return v;
      // The latest shorthand that says something about it.
      let found, longs = 0;
      for (const [k, [sv, i]] of m) if (SHORTHANDS.has(k)) { const e = expandDecl(k, sv).find(e => e[0] === p); if (e) found = [e[1], i]; } else longs++;
      if (found || longs < 2) return found;
      if (FOUR.test(p)) {
        const s = sidesOf(p).map(x => this.__rc_find(x));
        if (s.some(x => !x || x[1] !== s[0][1])) return undefined;
        const [a, b, c, d] = s.map(x => x[0]);
        return [b !== d ? [a, b, c, d].join(" ") : a !== c ? [a, b, c].join(" ") : a !== b ? a + " " + b : a, s[0][1]];
      }
      if (p === "overflow") { const x = m.get("overflow-x"), y = m.get("overflow-y"); if (x && y) return [x[0] === y[0] ? x[0] : x[0] + " " + y[0], x[1]]; }
    }
    getPropertyValue(p) { p = cssNameOf(p); const v = p && this.__rc_find(p); return v ? v[0] : ""; }
    getPropertyPriority(p) { p = cssNameOf(p); const v = p && this.__rc_find(p); return v && v[1] ? "important" : ""; }
    setProperty(p, v, prio) { p = cssNameOf(p); if (p) this.__rc_put(p, v, prio); }
    __rc_put(p, v, prio) {
      v = v === null || v === undefined ? "" : String(v).trim();
      if (!v) { this.removeProperty(p); return; }
      const imp = prio !== undefined && prio !== null && prio !== "";
      if (imp && String(prio).toLowerCase() !== "important") return;
      if (!H.cssValid(p, v)) return;
      const m = this.__rc_map(), old = m.get(p);
      if (old && old[0] === v && old[1] === imp && [...m.keys()].pop() === p) return;
      // A shorthand replaces its parts, and what is set last counts.
      if (SHORTHANDS.has(p)) { m.delete(p); for (const [k] of expandDecl(p, v)) m.delete(k); }
      else if (old && [...m.keys()].some(k => SHORTHANDS.has(k))) m.delete(p);
      m.set(p, [v, imp]);
      this.__rc_save(m);
    }
    removeProperty(p) {
      p = cssNameOf(p); if (!p) return "";
      const m = this.__rc_map(), old = this.__rc_find(p);
      if (!old) return "";
      const gone = new Set([p, ...expandDecl(p, SHORTHANDS.has(p) ? old[0] : "").map(e => e[0])]);
      if (FOUR.test(p)) sidesOf(p).forEach(s => gone.add(s));
      // Of a shorthand the other parts stay.
      const next = new Map();
      for (const [k, d] of m) {
        if (gone.has(k)) continue;
        const parts = SHORTHANDS.has(k) ? expandDecl(k, d[0]) : [];
        if (parts.some(e => gone.has(e[0]))) { for (const [n, v] of parts) if (!gone.has(n)) next.set(n, [v, d[1]]); } else next.set(k, d);
      }
      this.__rc_text = null;
      this.__rc_save(next);
      return old[0];
    }
    get cssText() { const t = this.__rc_el ? this.__rc_el.getAttribute("style") || "" : ""; return t; }
    set cssText(v) { if (this.__rc_el) { this.__rc_el.setAttribute("style", v === null ? "" : String(v)); H.styleOwn(this.__rc_el.__rc_id); } }
    __rc_names() { propOf("all"); const o = []; for (const [k, [v]] of this.__rc_map()) { const e = expandDecl(k, v); if (e.length) o.push(...e.map(x => x[0])); else o.push(k); } return [...new Set(o)]; }
    get length() { return this.__rc_names().length; }
    item(i) { return this.__rc_names()[i] || ""; }
    [Symbol.iterator]() { return Array.from({ length: this.length }, (_, i) => this.item(i))[Symbol.iterator](); }
  }
  const isIndex = k => /^(0|[1-9]\d*)$/.test(k);
  const styleProxy = el => new Proxy(new CSSStyleDeclaration(el), {
    get(t, k) {
      if (typeof k !== "string") return t[k];
      const p = propOf(k);
      if (p) { const v = t.__rc_find(p); return v ? v[0] : ""; }
      if (isIndex(k)) return t.item(+k) || undefined;
      const v = t[k]; return typeof v === "function" && k !== "constructor" ? v.bind(t) : v;
    },
    set(t, k, v) {
      const p = typeof k === "string" ? propOf(k) : null;
      if (p) t.__rc_put(p, v); else t[k] = v;
      return true;
    },
    has(t, k) { return k in t || typeof k === "string" && (propOf(k) !== null || isIndex(k) && +k < t.length); },
  });
  const datasetProxy = el => new Proxy({}, {
    get(_, k) { if (typeof k !== "string") return undefined; const v = el.getAttribute("data-" + camelToKebab(k)); return v === null ? undefined : v; },
    set(_, k, v) { el.setAttribute("data-" + camelToKebab(k), String(v)); return true; },
    deleteProperty(_, k) { el.removeAttribute("data-" + camelToKebab(k)); return true; },
    has(_, k) { return el.hasAttribute("data-" + camelToKebab(String(k))); },
    ownKeys() { return el.getAttributeNames().filter(n => n.startsWith("data-")).map(n => kebabToCamel(n.slice(5))); },
    getOwnPropertyDescriptor(_, k) { const v = el.getAttribute("data-" + camelToKebab(String(k))); return v === null ? undefined : { value: v, enumerable: true, configurable: true, writable: true }; },
  });

  // Attributes as nodes. Firefox's Attr is a Node, so the shaping below
  // makes Node.prototype its parent: every Node member an Attr can be
  // asked for is answered here, without a node id.
  class Attr {
    constructor(el, name, value) { this.__rc_el = el; this.__rc_name = name; this.__rc_value = value; }
    get name() { return this.__rc_name; }
    get localName() { return this.__rc_name; }
    get nodeName() { return this.__rc_name; }
    get nodeType() { return 2; }
    get value() { return this.__rc_value; }
    set value(v) { v = String(v); if (this.__rc_el) this.__rc_el.setAttribute(this.__rc_name, v); this.__rc_value = v; }
    get nodeValue() { return this.__rc_value; }
    set nodeValue(v) { this.value = v; }
    get textContent() { return this.__rc_value; }
    set textContent(v) { this.value = v; }
    get ownerElement() { return this.__rc_el; }
    get ownerDocument() { return DOC; }
    get namespaceURI() { return null; }
    get prefix() { return null; }
    get specified() { return true; }
    get parentNode() { return null; }
    get parentElement() { return null; }
    get childNodes() { return []; }
    get firstChild() { return null; }
    get lastChild() { return null; }
    get nextSibling() { return null; }
    get previousSibling() { return null; }
    get isConnected() { return !!(this.__rc_el && this.__rc_el.isConnected); }
    get baseURI() { return DOC.baseURI; }
    hasChildNodes() { return false; }
    cloneNode() { return new Attr(null, this.__rc_name, this.__rc_value); }
    isEqualNode(o) { return !!o && o.nodeType === 2 && o.name === this.name && o.value === this.value; }
    isSameNode(o) { return o === this; }
    getRootNode() { return this; }
    contains(o) { return o === this; }
  }
  class NamedNodeMap extends Array { getNamedItem(n) { return this.find(a => a.name === n) || null; } item(i) { return this[i] || null; } }

  const STYLES = new WeakMap(), CLASSLISTS = new WeakMap(), DATASETS = new WeakMap();
  class Element extends Node {
    get tagName() { const n = H.nodeName(this.__rc_id); return H.isSvg(this.__rc_id) ? n : n.toUpperCase(); }
    get localName() { return H.nodeName(this.__rc_id); }
    get namespaceURI() { return H.isSvg(this.__rc_id) ? "http://www.w3.org/2000/svg" : "http://www.w3.org/1999/xhtml"; }
    get prefix() { return null; }
    get id() { return this.getAttribute("id") || ""; }
    set id(v) { this.setAttribute("id", v); }
    get className() { return this.getAttribute("class") || ""; }
    set className(v) { this.setAttribute("class", v); }
    get classList() { let c = CLASSLISTS.get(this); if (!c) { c = new DOMTokenList(this, "class"); CLASSLISTS.set(this, c); } return c; }
    get dataset() { let d = DATASETS.get(this); if (!d) { d = datasetProxy(this); DATASETS.set(this, d); } return d; }
    get style() { let s = STYLES.get(this); if (!s) { s = styleProxy(this); STYLES.set(this, s); } return s; }
    set style(v) { this.setAttribute("style", String(v)); }
    get attributes() { const m = new NamedNodeMap(); for (const [k, v] of H.attrs(this.__rc_id)) m.push(new Attr(this, k, v)); return m; }
    getAttribute(n) { return H.getAttr(this.__rc_id, String(n).toLowerCase()); }
    getAttributeNS(_, n) { return this.getAttribute(n); }
    getAttributeNames() { return H.attrs(this.__rc_id).map(a => a[0]); }
    getAttributeNode(n) { const v = this.getAttribute(n); return v === null ? null : new Attr(this, n, v); }
    hasAttribute(n) { return H.getAttr(this.__rc_id, String(n).toLowerCase()) !== null; }
    hasAttributes() { return H.attrs(this.__rc_id).length > 0; }
    setAttribute(n, v) {
      n = String(n).toLowerCase(); v = String(v);
      const old = H.getAttr(this.__rc_id, n);
      H.setAttr(this.__rc_id, n, v);
      changed("attributes", this, { attributeName: n, oldValue: old });
      attrHook(this, n);
      if (CE.size) { const def = CE.get(this.localName); if (def && def.observed.includes(n)) ceCall(this, "attributeChangedCallback", n, old, v); }
    }
    setAttributeNS(_, n, v) { this.setAttribute(n, v); }
    removeAttribute(n) {
      n = String(n).toLowerCase(); const old = H.getAttr(this.__rc_id, n); if (old === null) return;
      H.removeAttr(this.__rc_id, n); changed("attributes", this, { attributeName: n, oldValue: old });
      if (CE.size) { const def = CE.get(this.localName); if (def && def.observed.includes(n)) ceCall(this, "attributeChangedCallback", n, old, null); }
    }
    removeAttributeNS(_, n) { this.removeAttribute(n); }
    toggleAttribute(n, f) { const has = this.hasAttribute(n); const want = f === undefined ? !has : !!f; if (want && !has) this.setAttribute(n, ""); else if (!want && has) this.removeAttribute(n); return want; }
    get innerHTML() { return H.html(this.__rc_id, false); }
    set innerHTML(v) { const gone = ceChildrenLeaving(this); H.setHTML(this.__rc_id, String(v == null ? "" : v)); ceLeft(gone); afterInsert(this, true); changed("childList", this); }
    get outerHTML() { return H.html(this.__rc_id, true); }
    set outerHTML(v) { const p = this.parentNode; if (!p) return; const t = DOC.createElement("template"); t.innerHTML = v; const f = t.content; p.insertBefore(f, this); this.remove(); }
    insertAdjacentHTML(pos, html) {
      const t = DOC.createElement("template"); t.innerHTML = html; const frag = t.content;
      this.insertAdjacentElement(pos, frag);
    }
    insertAdjacentElement(pos, el) {
      switch (String(pos).toLowerCase()) {
        case "beforebegin": if (this.parentNode) this.parentNode.insertBefore(el, this); break;
        case "afterbegin": this.insertBefore(el, this.firstChild); break;
        case "beforeend": this.appendChild(el); break;
        case "afterend": if (this.parentNode) this.parentNode.insertBefore(el, this.nextSibling); break;
      }
      return el;
    }
    insertAdjacentText(pos, text) { this.insertAdjacentElement(pos, DOC.createTextNode(text)); }
    get nextElementSibling() { return wrap(H.sibling(this.__rc_id, 1, true)); }
    get previousElementSibling() { return wrap(H.sibling(this.__rc_id, -1, true)); }
    matches(s) { const r = H.matches(this.__rc_id, String(s)); if (r === null) throw new DOMException(qsContext(this, "matches") + ": '" + s + "' is not a valid selector", "SyntaxError"); return r; }
    webkitMatchesSelector(s) { return this.matches(s); }
    closest(s) { let n = this; while (n && n.nodeType === 1) { if (n.matches(s)) return n; n = n.parentNode; } return null; }
    getBoundingClientRect() { const r = H.rect(this.__rc_id); return new DOMRect(r[0] - G.scrollX, r[1] - G.scrollY, r[2], r[3]); }
    getClientRects() { const r = this.getBoundingClientRect(); return r.width || r.height ? [r] : []; }
    get offsetWidth() { return Math.round(H.rect(this.__rc_id)[2]); }
    get offsetHeight() { return Math.round(H.rect(this.__rc_id)[3]); }
    get offsetLeft() { return Math.round(offsetPos(this)[0]); }
    get offsetTop() { return Math.round(offsetPos(this)[1]); }
    // CSSOM View: the nearest positioned ancestor (or table cell / table
    // for static elements), else <body>; null when not rendered or fixed.
    get offsetParent() {
      const d = DOC;
      if (!this.isConnected || this === d.body || this === d.documentElement) return null;
      const cs = getComputedStyle(this);
      if (cs.display === "none" || cs.position === "fixed") return null;
      const isStatic = cs.position === "static";
      let found = null;
      for (let p = this.parentElement; p; p = p.parentElement) {
        const ps = getComputedStyle(p);
        if (ps.display === "none") return null;
        if (found) continue;
        if (p === d.body) { found = p; continue; }
        if (ps.position !== "static" || (ps.transform && ps.transform !== "none") || (isStatic && /^(td|th|table)$/.test(p.localName))) found = p;
      }
      return found;
    }
    // Scroll containers report their padding box and scrollable size;
    // other elements their border box.
    get clientWidth() { if (this === DOC.documentElement) return G.innerWidth; const i = H.scrollInfo(this.__rc_id); return i[4] ? Math.round(i[4]) : this.offsetWidth; }
    get clientHeight() { if (this === DOC.documentElement) return G.innerHeight; const i = H.scrollInfo(this.__rc_id); return i[5] ? Math.round(i[5]) : this.offsetHeight; }
    get clientLeft() { return Math.round(parseFloat(getComputedStyle(this).borderLeftWidth) || 0); }
    get clientTop() { return Math.round(parseFloat(getComputedStyle(this).borderTopWidth) || 0); }
    get scrollWidth() { const i = H.scrollInfo(this.__rc_id); return i[2] ? Math.round(i[2]) : this.clientWidth; }
    get scrollHeight() { if (this === DOC.documentElement) return Math.max(Math.round(H.rect(this.__rc_id)[3]), Math.round(H.docHeight()), G.innerHeight); const i = H.scrollInfo(this.__rc_id); return i[3] ? Math.round(i[3]) : this.clientHeight; }
    // The root element scrolls the page (document.scrollingElement).
    get scrollTop() { return this === DOC.documentElement ? G.scrollY : H.scrollInfo(this.__rc_id)[1]; }
    set scrollTop(v) { if (this === DOC.documentElement) { G.scrollTo(G.scrollX, +v || 0); return; } H.scrollElementTo(this.__rc_id, NaN, +v || 0); ioSchedule(0); }
    get scrollLeft() { return H.scrollInfo(this.__rc_id)[0]; }
    set scrollLeft(v) { H.scrollElementTo(this.__rc_id, +v || 0, NaN); ioSchedule(0); }
    scrollIntoView() { H.scrollIntoView(this.__rc_id); ioSchedule(0); }
    scrollIntoViewIfNeeded() { this.scrollIntoView(); }
    scrollTo(a, b) {
      let x = NaN, y = NaN;
      if (a !== null && typeof a === "object") { if ("left" in a) x = +a.left; if ("top" in a) y = +a.top; }
      else if (a !== undefined) { x = +a || 0; y = +b || 0; }
      H.scrollElementTo(this.__rc_id, x, y); ioSchedule(0);
    }
    scroll(a, b) { this.scrollTo(a, b); }
    scrollBy(a, b) {
      const i = H.scrollInfo(this.__rc_id);
      let dx = 0, dy = 0;
      if (a !== null && typeof a === "object") { dx = +a.left || 0; dy = +a.top || 0; } else { dx = +a || 0; dy = +b || 0; }
      H.scrollElementTo(this.__rc_id, i[0] + dx, i[1] + dy); ioSchedule(0);
    }
    focus() { if (DOC.__rc_focus !== this) { H.setFocus(this.__rc_id); focusTo(this); } }
    blur() { if (DOC.__rc_focus === this) { H.setFocus(-1); focusTo(null); } }
    click() { this.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true })); }
    attachShadow(init) {
      if (!init || (init.mode !== "open" && init.mode !== "closed")) throw new TypeError("Element.attachShadow: Missing required 'mode' member of ShadowRootInit.");
      const r = H.attachShadow(this.__rc_id, init.mode);
      if (r === -2) throw new DOMException("Element.attachShadow: Unable to re-attach to existing ShadowDOM", "NotSupportedError");
      if (r < 0) throw new DOMException("Element.attachShadow: Operation is not supported", "NotSupportedError");
      SHADOW_USED = true;
      const w = wrap(r);
      w.__rc_init = init;
      return w;
    }
    get shadowRoot() { const r = H.shadowRoot(this.__rc_id); return r >= 0 && H.shadowMode(r) === "open" ? wrap(r) : null; }
    animate(keyframes, options) { return startAnimation(this, keyframes, options); }
    getAnimations() { return [...ANIMATIONS.values()].filter(a => a.effect.target === this); }
    requestFullscreen() {
      if (!this.isConnected) return Promise.reject(new TypeError("Fullscreen request denied"));
      if (FS_EL === this) return Promise.resolve();
      if (!H.setFullscreen(this.__rc_id)) return Promise.reject(new TypeError("Fullscreen request denied"));
      const old = FS_EL;
      FS_EL = this;
      return new Promise(res => setTimeout(() => {
        fullscreenEvent(this);
        if (old && old !== this && old.isConnected) fullscreenEvent(old);
        res();
      }, 0));
    }
    webkitRequestFullscreen() { return this.requestFullscreen(); }
    webkitRequestFullScreen() { return this.requestFullscreen(); }
    mozRequestFullScreen() { return this.requestFullscreen(); }
    setPointerCapture() {} releasePointerCapture() {} hasPointerCapture() { return false; }
    get slot() { return this.getAttribute("slot") || ""; }
    set slot(v) { this.setAttribute("slot", String(v)); }
    get assignedSlot() { return assignedSlotOf(this); }
  }
  mixin(Element, childMixin);
  mixin(Element, parentMixin);

  // Reflected HTML attributes.
  const reflect = (C, props) => { for (const p of props) { const a = p.toLowerCase(); Object.defineProperty(C.prototype, p, { get() { const v = this.getAttribute(a); return v === null ? "" : v; }, set(v) { this.setAttribute(a, v); }, configurable: true }); } };
  const reflectBool = (C, props) => { for (const p of props) { const a = p.toLowerCase(); Object.defineProperty(C.prototype, p, { get() { return this.hasAttribute(a); }, set(v) { if (v) this.setAttribute(a, ""); else this.removeAttribute(a); }, configurable: true }); } };
  const reflectUrl = (C, props) => { for (const p of props) { const a = p.toLowerCase(); Object.defineProperty(C.prototype, p, { get() { const v = this.getAttribute(a); if (v === null) return ""; try { return new URL(v, DOC.baseURI).href; } catch (e) { return v; } }, set(v) { this.setAttribute(a, v); }, configurable: true }); } };

  // Custom elements.
  const CE = new Map(), CE_BY_CTOR = new Map(), CE_WAIT = new Map();
  let UPGRADING = -1;
  // Node ids of custom elements that have been constructed (by upgrade or
  // by their constructor), so each is constructed only once.
  const UPGRADED = new Set();
  // The wrapper being upgraded: scripts may already hold it, so it keeps
  // its identity (only its prototype changes), as in browsers.
  let UPGRADE_OBJ = null;
  // Template contents are copied without upgrading what is in them.
  let CLONING_TEMPLATE = 0;
  // Fragments that stand for an inert document (template contents and
  // copies of them): custom elements in them are not upgraded.
  const INERT = new WeakSet();
  function isInert(n) { while (n.parentNode) n = n.parentNode; return INERT.has(n); }
  // importNode copies into this document: defined elements are upgraded.
  function importInto(n, deep) {
    const c = wrap(H.clone(n.__rc_id, !!deep));
    if (deep) cloneTemplateContents(n, c);
    if (CE.size) ceUpgradeTree(c);
    return c;
  }
  function upgrade(id, def) {
    const el = upgradeOnly(id, def);
    // Upgrading reports the observed attributes the element already has.
    for (const a of def.observed) { const v = H.getAttr(id, a); if (v !== null) ceCall(el, "attributeChangedCallback", a, null, v); }
    return el;
  }
  // Upgrade every defined custom element in a tree, in tree order.
  function ceUpgradeTree(node) {
    const ids = node.nodeType === 1 ? [node.__rc_id] : [];
    if (node.nodeType === 1 || node.nodeType === 11) ids.push(...H.descendantElements(node.__rc_id));
    for (const id of ids) {
      const def = CE.get(H.nodeName(id));
      if (!def) continue;
      if (!UPGRADED.has(id)) upgrade(id, def);
    }
  }
  function upgradeOnly(id, def) {
    UPGRADING = id;
    UPGRADE_OBJ = WRAP.get(id) || null;
    let el;
    try { el = new def.C(); }
    catch (e) { reportError(e); el = null; }
    UPGRADING = -1;
    UPGRADE_OBJ = null;
    if (!el || el.__rc_id !== id) { el = WRAP.get(id) || Object.create(def.C.prototype); Object.setPrototypeOf(el, def.C.prototype); el.__rc_id = id; }
    WRAP.set(id, el);
    UPGRADED.add(id);
    return el;
  }
  function ceCall(el, cb, ...args) {
    const f = el && el[cb];
    if (typeof f === "function") { try { f.apply(el, args); } catch (e) { reportError(e); } }
  }
  // Children about to be dropped by textContent/innerHTML: the connected
  // ones get disconnectedCallback once they are gone (ceLeft).
  function ceChildrenLeaving(p) {
    return CE.size && p.isConnected ? Array.from(p.childNodes) : null;
  }
  function ceLeft(gone) { if (gone) for (const c of gone) ceConnected(c, false); }
  function ceConnected(node, on) {
    const ids = node.nodeType === 1 ? [node.__rc_id] : [];
    if (node.nodeType === 1 || node.nodeType === 11) ids.push(...H.descendantElements(node.__rc_id));
    for (const id of ids) {
      const def = CE.get(H.nodeName(id));
      if (!def) continue;
      const w = WRAP.get(id);
      if (!UPGRADED.has(id)) {
        // Not upgraded yet: connecting upgrades it (which runs its
        // connectedCallback); disconnecting a plain element does nothing.
        if (on) ceCall(upgrade(id, def), "connectedCallback");
        continue;
      }
      ceCall(w, on ? "connectedCallback" : "disconnectedCallback");
    }
  }

  class HTMLElement extends Element {
    constructor() {
      super();
      if (UPGRADING >= 0 && UPGRADE_OBJ) {
        const old = UPGRADE_OBJ;
        UPGRADE_OBJ = null; UPGRADING = -1;
        Object.setPrototypeOf(old, new.target.prototype);
        UPGRADED.add(old.__rc_id);
        return old;
      }
      if (UPGRADING >= 0) { this.__rc_id = UPGRADING; UPGRADING = -1; }
      else {
        const name = CE_BY_CTOR.get(new.target);
        if (!name) throw new TypeError("Illegal constructor");
        this.__rc_id = H.createElement(name, false);
      }
      WRAP.set(this.__rc_id, this);
      UPGRADED.add(this.__rc_id);
    }
    attachInternals() { const SR = () => this.__rc_shadow || this.shadowRoot; return { setFormValue() {}, setValidity() {}, states: new CustomStateSet(this.__rc_id), get shadowRoot() { return SR(); }, form: null, labels: [], checkValidity: () => true, reportValidity: () => true }; }
    get title() { return this.getAttribute("title") || ""; } set title(v) { this.setAttribute("title", v); }
    get lang() { return this.getAttribute("lang") || ""; } set lang(v) { this.setAttribute("lang", v); }
    get dir() { return this.getAttribute("dir") || ""; } set dir(v) { this.setAttribute("dir", v); }
    get hidden() { return this.hasAttribute("hidden"); } set hidden(v) { if (v) this.setAttribute("hidden", ""); else this.removeAttribute("hidden"); }
    get tabIndex() { return parseInt(this.getAttribute("tabindex") || "-1", 10); } set tabIndex(v) { this.setAttribute("tabindex", v); }
    get innerText() { const t = H.innerText(this.__rc_id); return t === null ? this.textContent : t; }
    set innerText(v) {
      const parts = (v === null ? "" : String(v)).split(/\r\n|\r|\n/);
      if (parts.length === 1) { this.textContent = parts[0]; return; }
      const f = DOC.createDocumentFragment();
      parts.forEach((p, i) => { if (i) f.appendChild(DOC.createElement("br")); if (p) f.appendChild(DOC.createTextNode(p)); });
      this.replaceChildren(f);
    }
    get outerText() { return this.textContent; }
    get contentEditable() { return this.getAttribute("contenteditable") || "inherit"; } set contentEditable(v) { this.setAttribute("contenteditable", v); }
    get isContentEditable() { return this.hasAttribute("contenteditable"); }
    get draggable() { return this.getAttribute("draggable") === "true"; } set draggable(v) { this.setAttribute("draggable", String(!!v)); }
    get accessKey() { return this.getAttribute("accesskey") || ""; } set accessKey(v) { this.setAttribute("accesskey", v); }
    get inert() { return this.hasAttribute("inert"); } set inert(v) { if (v) this.setAttribute("inert", ""); else this.removeAttribute("inert"); }
    get popover() { return this.getAttribute("popover"); } set popover(v) { this.setAttribute("popover", v); }
    showPopover(o) { popoverShow(this, o && o.source); }
    hidePopover() { popoverHide(this); }
    togglePopover(o) {
      const force = typeof o === "boolean" ? o : o && typeof o === "object" ? o.force : undefined;
      const open = OPEN_POPOVERS.includes(this);
      if (force === true || (force === undefined && !open)) popoverShow(this, o && o.source); else popoverHide(this);
      return OPEN_POPOVERS.includes(this);
    }
  }
  // --- Popover API and modal dialogs (the top layer) --------------------
  const OPEN_POPOVERS = [];
  const MODALS = [];
  const POPOVER_INVOKER = new WeakMap();
  function popoverKind(el) { const v = (el.getAttribute("popover") || "").toLowerCase(); return v === "manual" ? "manual" : v === "hint" ? "hint" : "auto"; }
  function toggleEv(type, oldState, newState, cancelable) {
    const e = new Event(type, { cancelable });
    Object.defineProperty(e, "oldState", { value: oldState }); Object.defineProperty(e, "newState", { value: newState });
    return e;
  }
  function popoverShow(el, source) {
    if (!el.hasAttribute("popover")) throw new DOMException("Element does not have the popover attribute", "NotSupportedError");
    if (OPEN_POPOVERS.includes(el)) return;
    if (!el.isConnected) throw new DOMException("Element is not connected", "InvalidStateError");
    if (!el.dispatchEvent(toggleEv("beforetoggle", "closed", "open", true))) return;
    if (source) POPOVER_INVOKER.set(el, source);
    if (popoverKind(el) !== "manual") {
      // Opening an auto popover closes the others, except its ancestors.
      const inv = POPOVER_INVOKER.get(el);
      for (const p of OPEN_POPOVERS.slice().reverse()) {
        if (popoverKind(p) === "manual") continue;
        if (p.contains(el) || (inv && p.contains(inv))) break;
        popoverHide(p);
      }
    }
    OPEN_POPOVERS.push(el);
    H.setTopLayer(el.__rc_id, false, true);
    setTimeout(() => el.dispatchEvent(toggleEv("toggle", "closed", "open", false)), 0);
  }
  function popoverHide(el) {
    const i = OPEN_POPOVERS.indexOf(el);
    if (i < 0) return;
    // Auto popovers opened from inside this one close with it.
    for (const p of OPEN_POPOVERS.slice(i + 1).reverse()) if (popoverKind(p) !== "manual" && el.contains(POPOVER_INVOKER.get(p) || p)) popoverHide(p);
    el.dispatchEvent(toggleEv("beforetoggle", "open", "closed", false));
    const j = OPEN_POPOVERS.indexOf(el);
    if (j >= 0) OPEN_POPOVERS.splice(j, 1);
    H.setTopLayer(el.__rc_id, false, false);
    setTimeout(() => el.dispatchEvent(toggleEv("toggle", "open", "closed", false)), 0);
  }
  // Light dismiss: a press outside an auto popover (and its invoker)
  // closes it; Escape closes the topmost popover, else cancels a modal.
  function lightDismiss(target) {
    for (const p of OPEN_POPOVERS.slice().reverse()) {
      if (popoverKind(p) === "manual") continue;
      const inv = POPOVER_INVOKER.get(p);
      if (target && (p.contains(target) || (inv && inv.contains(target)))) break;
      if (target && target.closest && target.closest("[popovertarget]") && target.closest("[popovertarget]").getAttribute("popovertarget") === p.id) break;
      popoverHide(p);
    }
  }
  function escapeTopLayer() {
    const auto = OPEN_POPOVERS.filter(p => popoverKind(p) !== "manual");
    if (auto.length) { popoverHide(auto[auto.length - 1]); return true; }
    const d = MODALS[MODALS.length - 1];
    if (d) { if (d.dispatchEvent(new Event("cancel", { cancelable: true }))) d.close(); return true; }
    return false;
  }
  function invokeCommand(n) {
    const pt = n.getAttribute("popovertarget");
    if (pt) {
      const root = n.getRootNode();
      const t = (root.getElementById ? root.getElementById(pt) : null) || DOC.getElementById(pt);
      if (!t || !t.hasAttribute("popover")) return false;
      const a = (n.getAttribute("popovertargetaction") || "toggle").toLowerCase();
      const open = OPEN_POPOVERS.includes(t);
      if (a === "show" || (a === "toggle" && !open)) popoverShow(t, n); else if (a === "hide" || a === "toggle") popoverHide(t);
      return true;
    }
    const cf = n.getAttribute("commandfor");
    if (cf) {
      const t = DOC.getElementById(cf);
      if (!t) return false;
      const c = (n.getAttribute("command") || "").toLowerCase();
      const ce = new Event("command", { cancelable: true });
      Object.defineProperty(ce, "command", { value: n.getAttribute("command") || "" }); Object.defineProperty(ce, "source", { value: n });
      if (!t.dispatchEvent(ce)) return true;
      if (c === "show-popover") popoverShow(t, n);
      else if (c === "hide-popover") popoverHide(t);
      else if (c === "toggle-popover") { if (OPEN_POPOVERS.includes(t)) popoverHide(t); else popoverShow(t, n); }
      else if (c === "show-modal" && t.showModal) t.showModal();
      else if (c === "close" && t.close) t.close(n.value);
      else if (c === "request-close" && t.requestClose) t.requestClose(n.value);
      return true;
    }
    return false;
  }
  class SVGElement extends Element {
    get className() { const v = this.getAttribute("class") || ""; return { baseVal: v, animVal: v }; }
    set className(v) { this.setAttribute("class", v); }
    getBBox() { const r = H.rect(this.__rc_id); return new DOMRect(0, 0, r[2], r[3]); }
    get ownerSVGElement() { return this.closest("svg"); }
  }
  class HTMLAnchorElement extends HTMLElement {
    get href() { const v = this.getAttribute("href"); if (v === null) return ""; try { return new URL(v, DOC.baseURI).href; } catch (e) { return v; } }
    set href(v) { this.setAttribute("href", v); }
    get __rc_u() { try { return new URL(this.href); } catch (e) { return null; } }
    get protocol() { const u = this.__rc_u; return u ? u.protocol : ":"; } set protocol(v) { const u = this.__rc_u; if (u) { u.protocol = v; this.href = u.href; } }
    get host() { const u = this.__rc_u; return u ? u.host : ""; } set host(v) { const u = this.__rc_u; if (u) { u.host = v; this.href = u.href; } }
    get hostname() { const u = this.__rc_u; return u ? u.hostname : ""; } set hostname(v) { const u = this.__rc_u; if (u) { u.hostname = v; this.href = u.href; } }
    get port() { const u = this.__rc_u; return u ? u.port : ""; } set port(v) { const u = this.__rc_u; if (u) { u.port = v; this.href = u.href; } }
    get pathname() { const u = this.__rc_u; return u ? u.pathname : ""; } set pathname(v) { const u = this.__rc_u; if (u) { u.pathname = v; this.href = u.href; } }
    get search() { const u = this.__rc_u; return u ? u.search : ""; } set search(v) { const u = this.__rc_u; if (u) { u.search = v; this.href = u.href; } }
    get hash() { const u = this.__rc_u; return u ? u.hash : ""; } set hash(v) { const u = this.__rc_u; if (u) { u.hash = v; this.href = u.href; } }
    get origin() { const u = this.__rc_u; return u ? u.origin : ""; }
    toString() { return this.href; }
  }
  reflect(HTMLAnchorElement, ["target", "rel", "download", "hreflang", "type"]);
  // Image load state: 0 none, 1 pending, 2 loaded, 3 failed.
  const IMG_FIRED = new WeakMap();
  function imgEvent(el, ok) {
    const src = el.getAttribute("src") || "";
    if (IMG_FIRED.get(el) === src) return;
    IMG_FIRED.set(el, src);
    const ev = new Event(ok ? "load" : "error");
    ev.__rc_trusted = true;
    el.dispatchEvent(ev);
  }
  // <link rel=stylesheet> fires load/error once its sheet has arrived.
  const LINK_WAIT = new Map();
  function linkEvent(el, ok) {
    const ev = new Event(ok ? "load" : "error");
    ev.__rc_trusted = true;
    el.dispatchEvent(ev);
  }
  function linkCheck(el) {
    const href = el.href;
    if (!href) return;
    LINK_WAIT.delete(el);
    const s = H.sheetState(href);
    if (s >= 0) setTimeout(() => linkEvent(el, s === 1), 0);
    else LINK_WAIT.set(el, href);
  }
  // Fullscreen API state. The browser leaving fullscreen (Escape) calls
  // hookExitFullscreen.
  let FS_EL = null;
  function fullscreenEvent(el) {
    const t = el && el.isConnected ? el : DOC;
    for (const type of ["fullscreenchange", "webkitfullscreenchange"]) {
      try { t.dispatchEvent(new Event(type, { bubbles: true, composed: true })); } catch (e) { reportError(e); }
    }
  }
  function leaveFullscreen() {
    const el = FS_EL;
    if (!el) return;
    FS_EL = null;
    H.setFullscreen(-1);
    setTimeout(() => fullscreenEvent(el), 0);
  }
  H.hookExitFullscreen = function () { leaveFullscreen(); };
  // Named access on Window (HTML §7.2.2.3): `window.foo` / `foo` find the
  // element with id "foo" unless a real global of that name exists.
  H.hookNamedAccess = function () {
    nameFrames();
    for (const id of H.newIds()) {
      if (id in G) continue;
      try {
        Object.defineProperty(G, id, {
          configurable: true, enumerable: false,
          get() { return DOC.getElementById(id) || undefined; },
          set(v) { Object.defineProperty(G, id, { value: v, writable: true, configurable: true, enumerable: true }); },
        });
      } catch (e) {}
    }
  };
  H.hookSheetDone = function (url, ok) {
    for (const [el, href] of [...LINK_WAIT]) if (href === url) { LINK_WAIT.delete(el); linkEvent(el, ok); }
  };
  H.hookImageDone = function (ids, ok) { for (const id of ids) { const el = wrap(id); if (el) imgEvent(el, ok); } };
  // A source that is already loaded (or failed) still fires its event.
  function imgCheckCached(el) {
    setTimeout(() => {
      const s = H.imageState(el.__rc_id);
      if (s === 2 || s === 3) imgEvent(el, s === 2);
      else if (s === 0 && !el.isConnected && el.hasAttribute("src")) { if (!H.loadDetachedImage(el.__rc_id)) imgEvent(el, false); }
    }, 0);
  }
  class HTMLImageElement extends HTMLElement {
    get complete() { return H.imageState(this.__rc_id) !== 1; }
    get naturalWidth() { return H.imageSize(this.__rc_id)[0]; }
    get naturalHeight() { return H.imageSize(this.__rc_id)[1]; }
    get width() { return this.offsetWidth || this.naturalWidth; } set width(v) { this.setAttribute("width", v); }
    get height() { return this.offsetHeight || this.naturalHeight; } set height(v) { this.setAttribute("height", v); }
    get currentSrc() { return this.src; }
    decode() { return Promise.resolve(); }
  }
  reflectUrl(HTMLImageElement, ["src"]);
  reflect(HTMLImageElement, ["alt", "srcset", "sizes", "loading", "decoding", "crossOrigin", "referrerPolicy", "useMap"]);
  class HTMLScriptElement extends HTMLElement {
    get text() { return this.textContent; } set text(v) { this.textContent = v; }
  }
  reflectUrl(HTMLScriptElement, ["src"]);
  reflect(HTMLScriptElement, ["type", "charset", "crossOrigin", "integrity", "nonce", "referrerPolicy"]);
  reflectBool(HTMLScriptElement, ["async", "defer", "noModule"]);
  class HTMLLinkElement extends HTMLElement { get relList() { return new DOMTokenList(this, "rel"); } 
    get sheet() {
      if (!this.isConnected || !/(^|\s)stylesheet(\s|$)/i.test(this.getAttribute("rel") || "") || !this.href) return null;
      let s = SHEETS.get(this);
      if (!s) {
        // Rules added by scripts go into a sheet of their own after it.
        s = new CSSStyleSheet(); s.href = this.href;
        Object.defineProperty(s, "ownerNode", { value: this });
        s.__rc_sync = () => {
          if (!s.__rc_extra) { s.__rc_extra = DOC.createElement("style"); this.parentNode.insertBefore(s.__rc_extra, this.nextSibling); }
          s.__rc_extra.textContent = s.__rc_rules.join("\n");
        };
        SHEETS.set(this, s);
      }
      return s;
    }
  }
  reflectUrl(HTMLLinkElement, ["href"]);
  reflect(HTMLLinkElement, ["rel", "media", "type", "as", "crossOrigin", "integrity", "sizes", "hreflang", "nonce"]);
  const SHEETS = new WeakMap();
  let ADOPTED = [];
  class CSSStyleSheet {
    constructor() { this.__rc_rules = []; this.__rc_owner = null; this.disabled = false; this.media = { mediaText: "", length: 0 }; this.href = null; this.title = null; this.type = "text/css"; }
    get cssRules() { return this.__rc_rules.map(t => ({ cssText: t, selectorText: t.slice(0, t.indexOf("{")).trim(), style: {}, type: 1 })); }
    get rules() { return this.cssRules; }
    get ownerNode() { return this.__rc_owner; }
    insertRule(rule, index) {
      rule = String(rule);
      if (index === undefined) index = 0;
      if (index < 0 || index > this.__rc_rules.length) throw new DOMException("index out of range", "IndexSizeError");
      if (!/[{}]/.test(rule) && !/^\s*@import/.test(rule)) throw new DOMException("Failed to parse the rule", "SyntaxError");
      this.__rc_rules.splice(index, 0, rule); this.__rc_sync(); return index;
    }
    deleteRule(i) { if (i < 0 || i >= this.__rc_rules.length) throw new DOMException("index out of range", "IndexSizeError"); this.__rc_rules.splice(i, 1); this.__rc_sync(); }
    addRule(sel, style, i) { this.insertRule(sel + "{" + style + "}", i === undefined ? this.__rc_rules.length : i); return -1; }
    removeRule(i) { this.deleteRule(i || 0); }
    replaceSync(text) { this.__rc_rules = String(text) ? [String(text)] : []; this.__rc_sync(); }
    replace(text) { this.replaceSync(text); return Promise.resolve(this); }
    __rc_sync() {
      if (this.__rc_owner) H.setSheetText(this.__rc_owner.__rc_id, this.__rc_rules.join("\n"));
      else {
        if (ADOPTED.includes(this)) syncAdopted();
        for (const [root, list] of SHADOW_ADOPTED) if (list.includes(this)) syncShadowAdopted(root);
      }
    }
  }
  function syncAdopted() { H.setAdoptedCss(ADOPTED.map(s => s.__rc_rules.join("\n")).join("\n")); }
  class HTMLStyleElement extends HTMLElement {
    get sheet() {
      // Also for one in the document of a frame or of createHTMLDocument().
      if (!this.isConnected && !this.parentNode) return null;
      let s = SHEETS.get(this);
      if (!s) { s = new CSSStyleSheet(); s.__rc_owner = this; SHEETS.set(this, s); }
      return s;
    }
  }
  reflect(HTMLStyleElement, ["media", "type", "nonce"]);
  // A template's content is one persistent fragment (scripts such as
  // Polymer edit it and stamp copies). Parsed children move into it on
  // first use; markup assigned later replaces it.
  const TEMPLATE_CONTENT = new WeakMap();
  // The host clones the tree but not template contents (they live in
  // fragments outside it): copy them for every nested template.
  function cloneTemplateContents(src, dst) {
    if ((src.nodeType !== 1 && src.nodeType !== 11) || !src.querySelectorAll) return;
    const a = src.querySelectorAll("template");
    if (!a.length) return;
    const b = dst.querySelectorAll("template");
    for (let i = 0; i < a.length && i < b.length; i++) {
      if (TEMPLATE_CONTENT.has(a[i]) && !a[i].firstChild) { CLONING_TEMPLATE++; try { TEMPLATE_CONTENT.set(b[i], a[i].content.cloneNode(true)); } finally { CLONING_TEMPLATE--; } }
    }
  }
  class HTMLTemplateElement extends HTMLElement {
    get content() {
      let f = TEMPLATE_CONTENT.get(this);
      const kids = this.childNodes;
      if (!f || kids.length) {
        if (!f) { f = DOC.createDocumentFragment(); INERT.add(f); TEMPLATE_CONTENT.set(this, f); }
        else if (kids.length) while (f.firstChild) f.removeChild(f.firstChild);
        for (const c of Array.from(kids)) f.appendChild(c);
      }
      return f;
    }
    cloneNode(deep) {
      const c = wrap(H.clone(this.__rc_id, false));
      if (deep) { CLONING_TEMPLATE++; try { TEMPLATE_CONTENT.set(c, this.content.cloneNode(true)); } finally { CLONING_TEMPLATE--; } }
      return c;
    }
    get innerHTML() {
      const esc = t => t.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
      return Array.from(this.content.childNodes).map(n => n.nodeType === 1 ? n.outerHTML : n.nodeType === 3 ? esc(n.data) : n.nodeType === 8 ? "<!--" + n.data + "-->" : "").join("");
    }
    set innerHTML(v) {
      Object.getOwnPropertyDescriptor(Element.prototype, "innerHTML").set.call(this, v);
      void this.content;
    }
    get outerHTML() {
      const h = H.html(this.__rc_id, true), end = h.lastIndexOf("</template>");
      return end < 0 ? h : h.slice(0, end) + this.innerHTML + h.slice(end);
    }
  }
  // Constraint validation (HTML §4.10.20).
  const CUSTOM_ERROR = new WeakMap(), VALIDITY = new WeakMap();
  const EMAIL = /^[a-zA-Z0-9.!#$%&'*+\/=?^_`{|}~-]+@[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?(?:\.[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?)*$/;
  const isFieldDisabled = e => {
    if (e.hasAttribute("disabled")) return true;
    for (let f = e.closest("fieldset[disabled]"); f; f = f.parentNode && f.parentNode.closest ? f.parentNode.closest("fieldset[disabled]") : null) {
      const l = [...f.children].find(c => c.localName === "legend");
      if (!l || !l.contains(e)) return true;
    }
    return false;
  };
  const isChecked = e => {
    if (isFieldDisabled(e) || e.closest("datalist")) return false;
    if (e.localName === "input") return !/^(hidden|reset|button)$/.test(e.type) && !(e.hasAttribute("readonly") && !/^(checkbox|radio|file|range|color|submit|image)$/.test(e.type));
    return e.localName === "textarea" ? !e.hasAttribute("readonly") : e.localName === "select" || (e.localName === "button" && e.type === "submit");
  };
  function flaws(e) {
    const f = {}, tag = e.localName, type = tag === "input" ? e.type : tag, custom = CUSTOM_ERROR.get(e);
    if (custom) f.customError = custom;
    if (tag === "button" || /^(submit|image)$/.test(type)) return f;
    const req = e.hasAttribute("required"), v = e.value, attr = n => e.getAttribute(n);
    if (type === "checkbox") { if (req && !e.checked) f.valueMissing = "Please check this box if you want to proceed."; return f; }
    if (type === "radio") { const g = radioGroup(e); if (g.some(o => o.hasAttribute("required")) && !g.some(o => o.checked)) f.valueMissing = "Please select one of these options."; return f; }
    if (type === "file") { if (req && !H.files(e.__rc_id).length) f.valueMissing = "Please select a file."; return f; }
    if (type === "select") { if (req && !v) f.valueMissing = "Please select an item in the list."; return f; }
    if (!v) { if (req) f.valueMissing = "Please fill out this field."; return f; }
    if (type === "email" && !(e.hasAttribute("multiple") ? v.split(",") : [v]).every(x => EMAIL.test(x.trim()))) f.typeMismatch = "Please enter an email address.";
    if (type === "url") { try { new URL(v); } catch (x) { f.typeMismatch = "Please enter a URL."; } }
    if (/^(text|search|url|tel|email|password)$/.test(type) && attr("pattern") !== null) {
      let re = null;
      for (const flag of ["v", "u"]) if (!re) { try { re = new RegExp("^(?:" + attr("pattern") + ")$", flag); } catch (x) {} }
      if (re && !re.test(v)) f.patternMismatch = "Please match the requested format" + (attr("title") ? ": " + attr("title") : ".");
    }
    // Lengths limit what is typed, not what the page itself put there.
    if (v !== e.defaultValue && /^(text|search|url|tel|email|password|textarea)$/.test(type)) {
      const lo = parseInt(attr("minlength"), 10), hi = parseInt(attr("maxlength"), 10);
      if (lo > v.length) f.tooShort = "Please use at least " + lo + " characters (you are currently using " + v.length + " characters).";
      if (hi >= 0 && v.length > hi) f.tooLong = "Please shorten this text to " + hi + " characters or less.";
    }
    if (type === "number" || type === "range") {
      const n = Number(v), num = a => { const x = attr(a); return x === null || x.trim() === "" ? NaN : Number(x); };
      if (Number.isNaN(n)) { f.badInput = "Please enter a number."; return f; }
      const lo = num("min"), hi = num("max");
      if (n < lo) f.rangeUnderflow = "Please select a value that is no less than " + lo + ".";
      if (n > hi) f.rangeOverflow = "Please select a value that is no more than " + hi + ".";
      if (String(attr("step")).toLowerCase() !== "any") {
        const st = num("step") > 0 ? num("step") : 1, d = Number(e.defaultValue), base = !Number.isNaN(lo) ? lo : e.defaultValue && !Number.isNaN(d) ? d : 0, k = (n - base) / st;
        if (Math.abs(k - Math.round(k)) > 1e-7 * Math.max(1, Math.abs(k))) f.stepMismatch = "Please select a valid value. The nearest valid values are " + +(base + Math.floor(k) * st).toFixed(10) + " and " + +(base + Math.ceil(k) * st).toFixed(10) + ".";
      }
    }
    if (/^(date|month|week|time|datetime-local)$/.test(type)) {
      if (attr("min") && v < attr("min")) f.rangeUnderflow = "Please select a value that is no earlier than " + attr("min") + ".";
      if (attr("max") && v > attr("max")) f.rangeOverflow = "Please select a value that is no later than " + attr("max") + ".";
    }
    return f;
  }
  const flawsOf = e => isChecked(e) ? flaws(e) : {};
  const VALIDITY_FLAGS = ["valueMissing", "typeMismatch", "patternMismatch", "tooLong", "tooShort", "rangeUnderflow", "rangeOverflow", "stepMismatch", "badInput", "customError"];
  class ValidityState { constructor() { throw new TypeError("Illegal constructor."); } get valid() { return !Object.keys(flaws(VALIDITY.get(this))).length; } }
  for (const k of VALIDITY_FLAGS) Object.defineProperty(ValidityState.prototype, k, { get() { return k in flaws(VALIDITY.get(this)); }, enumerable: true, configurable: true });
  // Checks `e` and tells its listeners; `show`: also the user.
  function checkField(e, show) {
    const bad = Object.values(flawsOf(e));
    if (!bad.length) return true;
    if (e.dispatchEvent(new Event("invalid", { cancelable: true })) && show) { e.focus(); H.notice(bad[0]); }
    return false;
  }
  function checkForm(form, show) {
    let ok = true;
    for (const e of form.elements) if (e.localName !== "fieldset" && !checkField(e, show && ok)) ok = false;
    return ok;
  }
  const VALIDATED = Object.getOwnPropertyDescriptors({
    get willValidate() { return isChecked(this); },
    get validity() { let v = this.__rc_validity; if (!v) { v = Object.create(ValidityState.prototype); VALIDITY.set(v, this); hidden(this, "__rc_validity", v); } return v; },
    get validationMessage() { return Object.values(flawsOf(this))[0] || ""; },
    checkValidity() { return checkField(this, false); },
    reportValidity() { return checkField(this, true); },
    setCustomValidity(m) { m = String(m); if (m) CUSTOM_ERROR.set(this, m); else CUSTOM_ERROR.delete(this); },
  });
  H.hookValidate = function (form, by) {
    const f = wrap(form), b = by >= 0 ? wrap(by) : null;
    return !f || f.hasAttribute("novalidate") || !!(b && b.hasAttribute("formnovalidate")) || checkForm(f, true);
  };
  // The files chosen in a field. They are read when a script asks.
  const FILE_LISTS = new WeakMap();
  class FileList { constructor() { throw new TypeError("Illegal constructor."); } item(i) { return this[i] || null; } *[Symbol.iterator]() { for (let i = 0; i < this.length; i++) yield this[i]; } }
  function fileList(files) {
    const l = Object.create(FileList.prototype);
    files.forEach((f, i) => Object.defineProperty(l, i, { value: f, enumerable: true, configurable: true }));
    return Object.defineProperty(l, "length", { value: files.length, configurable: true });
  }
  function chosenFiles(e) {
    const found = H.files(e.__rc_id), key = JSON.stringify(found), was = FILE_LISTS.get(e);
    if (was && was.key === key) return was.list;
    const list = fileList(found.map(([name, type, size, time], i) => {
      const f = new File([], name, { type, lastModified: +time });
      let bytes = null;
      Object.defineProperty(f, "__rc_b", { get() {
        if (!bytes) { const b = H.fileBytes(e.__rc_id, i, name); if (!b) throw new DOMException("The file could not be read.", "NotReadableError"); bytes = new Uint8Array(b); }
        return bytes;
      }, configurable: true });
      Object.defineProperty(f, "size", { value: +size, configurable: true });
      return f;
    }));
    FILE_LISTS.set(e, { key, list });
    return list;
  }
  class HTMLInputElement extends HTMLElement {
    get value() {
      if (this.type === "file") { const f = H.files(this.__rc_id)[0]; return f ? "C:\\fakepath\\" + f[0] : ""; }
      const v = H.formValue(this.__rc_id); return v !== null ? v : this.localName === "textarea" ? this.textContent : this.getAttribute("value") || "";
    }
    set value(v) {
      if (this.type === "file") { if (String(v)) throw new DOMException("The value of a file field can only be set to an empty string.", "InvalidStateError"); H.clearFiles(this.__rc_id); return; }
      H.setFormValue(this.__rc_id, v === null ? "" : String(v));
    }
    get files() { return this.type === "file" ? chosenFiles(this) : null; }
    get valueAsNumber() { const v = this.value; if (/^(number|range)$/.test(this.type)) return v === "" ? NaN : Number(v); if (/^(date|month|time|datetime-local)$/.test(this.type)) return v ? Date.parse(this.type === "time" ? "1970-01-01T" + v + "Z" : this.type === "month" ? v + "-01" : this.type === "date" ? v : v + "Z") : NaN; return NaN; }
    set valueAsNumber(n) { this.value = Number.isNaN(+n) ? "" : /^(number|range)$/.test(this.type) ? String(+n) : new Date(+n).toISOString().slice(...({ date: [0, 10], month: [0, 7], time: [11, 16], "datetime-local": [0, 16] })[this.type] || [0, 0]); }
    get valueAsDate() { const n = /^(date|month|time)$/.test(this.type) ? this.valueAsNumber : NaN; return Number.isNaN(n) ? null : new Date(n); }
    set valueAsDate(d) { this.valueAsNumber = d === null ? NaN : d.getTime(); }
    stepUp(n = 1) { const st = Number(this.getAttribute("step")) || 1; let v = (this.valueAsNumber || 0) + n * st; const lo = parseFloat(this.getAttribute("min")), hi = parseFloat(this.getAttribute("max")); if (v < lo) v = lo; if (v > hi) v = hi; this.value = String(+v.toFixed(10)); }
    stepDown(n = 1) { this.stepUp(-n); }
    showPicker() { if (this.type === "file") H.pickFiles(this.__rc_id); else this.focus(); }
    get checked() { const c = H.formChecked(this.__rc_id); return c === null ? this.hasAttribute("checked") : c; }
    set checked(v) {
      v = !!v;
      H.setFormChecked(this.__rc_id, v);
      if (v && this.type === "radio") for (const o of radioGroup(this)) if (o !== this && o.checked) H.setFormChecked(o.__rc_id, false);
    }
    get defaultValue() { return this.getAttribute("value") || ""; } set defaultValue(v) { this.setAttribute("value", v); }
    get maxLength() { const v = parseInt(this.getAttribute("maxlength"), 10); return v >= 0 ? v : -1; }
    set maxLength(v) { if ((v |= 0) < 0) throw new DOMException("The length must not be negative.", "IndexSizeError"); this.setAttribute("maxlength", v); }
    get minLength() { const v = parseInt(this.getAttribute("minlength"), 10); return v >= 0 ? v : -1; }
    set minLength(v) { if ((v |= 0) < 0) throw new DOMException("The length must not be negative.", "IndexSizeError"); this.setAttribute("minlength", v); }
    get defaultChecked() { return this.hasAttribute("checked"); } set defaultChecked(v) { this.toggleAttribute("checked", !!v); }
    get type() { return (this.getAttribute("type") || "text").toLowerCase(); } set type(v) { this.setAttribute("type", v); }
    get form() { return this.closest("form"); }
    select() { H.setFieldSel(this.__rc_id, 0, this.value.length, false); }
    setSelectionRange(s, e, dir) { H.setFieldSel(this.__rc_id, s >>> 0, e >>> 0, dir === "backward"); }
    get selectionStart() { return H.fieldSel(this.__rc_id)[0]; }
    set selectionStart(v) { const s = H.fieldSel(this.__rc_id); v = v >>> 0; H.setFieldSel(this.__rc_id, v, Math.max(v, s[1]), false); }
    get selectionEnd() { return H.fieldSel(this.__rc_id)[1]; }
    set selectionEnd(v) { const s = H.fieldSel(this.__rc_id); v = v >>> 0; H.setFieldSel(this.__rc_id, Math.min(s[0], v), v, false); }
    get selectionDirection() { return H.fieldSel(this.__rc_id)[2] ? "backward" : "forward"; } set selectionDirection(v) { this.setSelectionRange(this.selectionStart, this.selectionEnd, v); }
    setRangeText(text, start, end, mode) {
      const s = H.fieldSel(this.__rc_id);
      if (start === undefined) { start = s[0]; end = s[1]; }
      const v = this.value, a = Math.min(start >>> 0, v.length), b = Math.min(Math.max(end >>> 0, a), v.length);
      this.value = v.slice(0, a) + text + v.slice(b);
      const e = a + String(text).length;
      if (mode === "select") H.setFieldSel(this.__rc_id, a, e, false);
      else if (mode === "start") H.setFieldSel(this.__rc_id, a, a, false);
      else if (mode === "end") H.setFieldSel(this.__rc_id, e, e, false);
      else H.setFieldSel(this.__rc_id, s[0], s[1], false);
    }
    get labels() {
      const out = [], id = this.id, root = this.getRootNode();
      for (const l of root.querySelectorAll ? root.querySelectorAll("label") : []) if (l.control === this || (id && l.htmlFor === id)) out.push(l);
      return Object.setPrototypeOf(out, NodeList.prototype);
    }
  }
  reflect(HTMLInputElement, ["name", "placeholder", "autocomplete", "pattern", "min", "max", "step", "accept", "inputMode", "enterKeyHint"]);
  reflectBool(HTMLInputElement, ["disabled", "required", "readOnly", "multiple", "autofocus"]);
  class HTMLTextAreaElement extends HTMLInputElement { get type() { return "textarea"; } get defaultValue() { return this.textContent; } set defaultValue(v) { this.textContent = v; } get textLength() { return this.value.length; } }
  class HTMLButtonElement extends HTMLElement { get type() { return (this.getAttribute("type") || "submit").toLowerCase(); } set type(v) { this.setAttribute("type", v); } get form() { return this.closest("form"); } get value() { return this.getAttribute("value") || ""; } set value(v) { this.setAttribute("value", v); } get disabled() { return this.hasAttribute("disabled"); } set disabled(v) { if (v) this.setAttribute("disabled", ""); else this.removeAttribute("disabled"); } }
  reflect(HTMLButtonElement, ["name"]);
  reflectBool(HTMLButtonElement, ["disabled"]);
  class HTMLSelectElement extends HTMLElement {
    get options() { return this.querySelectorAll("option"); }
    get selectedIndex() { const o = [...this.options]; const i = o.findIndex(x => x.selected); return i < 0 ? (o.length ? 0 : -1) : i; }
    set selectedIndex(i) { [...this.options].forEach((o, k) => o.selected = k === i); }
    get value() { const o = this.options[this.selectedIndex]; return o ? o.value : ""; }
    set value(v) { for (const o of this.options) o.selected = o.value === v; }
    get form() { return this.closest("form"); }
    get type() { return this.multiple ? "select-multiple" : "select-one"; }
  }
  for (const C of [HTMLInputElement, HTMLButtonElement, HTMLSelectElement]) Object.defineProperties(C.prototype, VALIDATED);
  reflect(HTMLSelectElement, ["name"]);
  reflectBool(HTMLSelectElement, ["disabled", "multiple", "required"]);
  class HTMLOptionElement extends HTMLElement {
    get value() { const v = this.getAttribute("value"); return v === null ? this.textContent.trim() : v; } set value(v) { this.setAttribute("value", v); }
    get text() { return this.textContent.trim().replace(/\s+/g, " "); } set text(v) { this.textContent = v; }
    get selected() { return this.hasAttribute("selected"); } set selected(v) { if (v) this.setAttribute("selected", ""); else this.removeAttribute("selected"); }
  }
  class HTMLFormElement extends HTMLElement {
    get elements() { return this.querySelectorAll("input,select,textarea,button"); }
    submit() { H.submitForm(this.__rc_id, -1); }
    requestSubmit(by) {
      if (!H.hookValidate(this.__rc_id, by ? by.__rc_id : -1)) return;
      const ev = new SubmitEvent("submit", { bubbles: true, cancelable: true, submitter: by || null });
      if (this.dispatchEvent(ev)) H.submitForm(this.__rc_id, by ? by.__rc_id : -1);
    }
    reset() {
      if (!this.dispatchEvent(new Event("reset", { bubbles: true, cancelable: true }))) return;
      for (const e of this.querySelectorAll("input,textarea,select")) {
        if (e.localName !== "input") continue;
        if (e.type === "file") { e.value = ""; continue; }
        if (/^(checkbox|radio)$/.test(e.type)) e.checked = e.defaultChecked;
        else if (!/^(submit|reset|button|image|file)$/.test(e.type)) e.value = e.defaultValue;
      }
    }
    checkValidity() { return checkForm(this, false); } reportValidity() { return checkForm(this, true); }
    get length() { return this.elements.length; }
  }
  reflectUrl(HTMLFormElement, ["action"]);
  reflect(HTMLFormElement, ["method", "name", "target", "enctype"]);
  // Same-origin about:blank frames get a window: a separate JS realm (own
  // intrinsics) with an empty document; browser APIs come from this window.
  // Frames that load a document are not supported yet (null).
  const FRAME_WIN = new WeakMap();
  let PLATFORM_GLOBALS = [];
  // Firefox has no Error.stackTraceLimit / Error.prepareStackTrace (V8's).
  // The engine keeps the limit once set, so set it and remove both.
  function firefoxErrors(E) {
    // QuickJS-ng extensions Firefox does not have
    const FP = Object.getPrototypeOf(E);
    for (const k of ["fileName", "lineNumber", "columnNumber"]) delete FP[k];
    // Firefox: Error.stackTraceLimit = 128 as a plain data property
    try { E.stackTraceLimit = 128; } catch (e) {}
    try { Object.defineProperty(E, "stackTraceLimit", { value: 128, writable: true, enumerable: true, configurable: true }); } catch (e) {}
    delete E.prepareStackTrace;
  }
  firefoxErrors(G.Error);
  function frameWindow(el) {
    let w = FRAME_WIN.get(el);
    if (w) return w;
    w = H.newRealm();
    firefoxErrors(w.Error);
    FRAME_WIN.set(el, w);
    const doc = DOC.implementation.createHTMLDocument("");
    const val = (k, v) => Object.defineProperty(w, k, { value: v, writable: true, configurable: true, enumerable: true });
    const get = (k, f) => Object.defineProperty(w, k, { get: f, configurable: true, enumerable: true });
    for (const k of PLATFORM_GLOBALS) {
      if (k in w) continue;
      const d = Object.getOwnPropertyDescriptor(G, k);
      if (!d) continue;
      if (d.get || d.set) Object.defineProperty(w, k, { get: d.get ? () => G[k] : undefined, set: d.set ? v => { G[k] = v; } : undefined, configurable: true, enumerable: d.enumerable });
      else Object.defineProperty(w, k, { value: d.value, writable: true, configurable: true, enumerable: d.enumerable });
    }
    get("window", () => w); get("self", () => w); get("frames", () => w);
    get("parent", () => G); get("top", () => G.top || G);
    get("frameElement", () => el);
    get("document", () => doc);
    val("opener", null);
    val("name", el.getAttribute("name") || "");
    val("length", 0);
    val("location", { href: "about:blank", protocol: "about:", host: "", hostname: "", port: "", pathname: "blank", search: "", hash: "",
      origin: G.location.origin, ancestorOrigins: [G.location.origin], toString() { return "about:blank"; }, assign(u) { el.src = u; }, replace(u) { el.src = u; }, reload() {} });
    // The frame's own Function.prototype.toString must also see built-ins.
    const t = function toString() { return nativeToString.call(this); };
    NATIVE.add(t);
    try { Object.defineProperty(w.Function.prototype, "toString", { value: t, writable: true, configurable: true, enumerable: false }); } catch (e) {}
    try { Object.defineProperty(w, Symbol.toStringTag, { value: "Window", configurable: true }); } catch (e) {}
    if (NO_EVAL) noEval(w);
    return w;
  }
  class HTMLIFrameElement extends HTMLElement {
    get contentWindow() {
      if (!this.isConnected) return null;
      const w = H.frameWin(this.__rc_id);
      nameFrames();
      return w ? windowOf(w) : frameWindow(this);
    }
    // Loaded documents are in a sandbox of their own, out of reach.
    get contentDocument() { return !this.isConnected || H.frameWin(this.__rc_id) ? null : frameWindow(this).document; }
  }
  reflectUrl(HTMLIFrameElement, ["src"]);
  reflect(HTMLIFrameElement, ["name", "srcdoc", "allow", "width", "height", "scrolling", "loading", "referrerPolicy"]);
  // Canvas 2D. State and paths live here; paths are kept in canvas pixels
  // (each point goes through the transform when it is added, as the
  // standard says) and drawn natively (H.cv*).
  const CV_KEY = {};
  const cvColors = new Map();
  const cvColor = c => {
    c = String(c);
    let v = cvColors.get(c);
    if (v === undefined) {
      v = H.cvColor(c); if (v.length !== 4) v = null;
      if (cvColors.size > 5000) cvColors.clear();
      cvColors.set(c, v);
    }
    return v;
  };
  const cvColorText = v => v[3] >= 1 ? "#" + v.slice(0, 3).map(x => Math.round(x * 255).toString(16).padStart(2, "0")).join("")
    : "rgba(" + v.slice(0, 3).map(x => Math.round(x * 255)).join(", ") + ", " + +v[3].toFixed(3) + ")";
  const CV_OPS = ["source-over", "source-in", "source-out", "source-atop", "destination-over", "destination-in", "destination-out",
    "destination-atop", "lighter", "copy", "xor", "multiply", "screen", "overlay", "darken", "lighten", "color-dodge", "color-burn",
    "hard-light", "soft-light", "difference", "exclusion", "hue", "saturation", "color", "luminosity"];
  const CV_CAPS = ["butt", "round", "square"], CV_JOINS = ["miter", "round", "bevel"];
  const mul = (m, n) => [m[0] * n[0] + m[2] * n[1], m[1] * n[0] + m[3] * n[1], m[0] * n[2] + m[2] * n[3], m[1] * n[2] + m[3] * n[3],
    m[0] * n[4] + m[2] * n[5] + m[4], m[1] * n[4] + m[3] * n[5] + m[5]];
  const invert = m => { const d = m[0] * m[3] - m[1] * m[2]; if (!d || !isFinite(d)) return null;
    return [m[3] / d, -m[1] / d, -m[2] / d, m[0] / d, (m[2] * m[5] - m[3] * m[4]) / d, (m[1] * m[4] - m[0] * m[5]) / d]; };
  class DOMPointReadOnly {
    constructor(x = 0, y = 0, z = 0, w = 1) { this.x = +x; this.y = +y; this.z = +z; this.w = +w; }
    static fromPoint(p) { return new this(p.x, p.y, p.z, p.w); }
    matrixTransform(m) { return DOMMatrix.fromMatrix(m || {}).transformPoint(this); }
    toJSON() { return { x: this.x, y: this.y, z: this.z, w: this.w }; }
  }
  class DOMPoint extends DOMPointReadOnly {}
  // The 2D part of DOMMatrix (3D entries keep their identity values).
  class DOMMatrixReadOnly {
    constructor(i) {
      let v = [1, 0, 0, 1, 0, 0];
      if (typeof i === "string") {
        const el = /matrix\(([^)]*)\)/.exec(i); if (el) v = el[1].split(/[\s,]+/).filter(Boolean).map(Number);
      } else if (i && i.length === 6) v = Array.from(i, Number);
      else if (i && i.length === 16) v = [i[0], i[1], i[4], i[5], i[12], i[13]].map(Number);
      else if (i !== undefined && !(i && i.length === undefined)) throw new TypeError("DOMMatrix: invalid argument");
      Object.defineProperty(this, "__rc_m", { value: v });
    }
    static fromMatrix(m) { const g = (a, b, d) => m[a] !== undefined ? +m[a] : m[b] !== undefined ? +m[b] : d;
      return new this([g("a", "m11", 1), g("b", "m12", 0), g("c", "m21", 0), g("d", "m22", 1), g("e", "m41", 0), g("f", "m42", 0)]); }
    static fromFloat32Array(a) { return new this(a); }
    static fromFloat64Array(a) { return new this(a); }
    get is2D() { return true; }
    get isIdentity() { return this.__rc_m.every((x, i) => x === (i === 0 || i === 3 ? 1 : 0)); }
    multiply(o) { return new DOMMatrix(mul(this.__rc_m, DOMMatrix.fromMatrix(o || {}).__rc_m)); }
    translate(x = 0, y = 0) { return new DOMMatrix(mul(this.__rc_m, [1, 0, 0, 1, +x, +y])); }
    scale(x = 1, y = x) { return new DOMMatrix(mul(this.__rc_m, [+x, 0, 0, +y, 0, 0])); }
    rotate(a = 0) { a = a * Math.PI / 180; const s = Math.sin(a), c = Math.cos(a); return new DOMMatrix(mul(this.__rc_m, [c, s, -s, c, 0, 0])); }
    inverse() { return new DOMMatrix(invert(this.__rc_m) || [NaN, NaN, NaN, NaN, NaN, NaN]); }
    transformPoint(p = {}) { const m = this.__rc_m, x = +(p.x || 0), y = +(p.y || 0); return new DOMPoint(m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5], p.z || 0, p.w === undefined ? 1 : p.w); }
    toFloat32Array() { return new Float32Array(this.toFloat64Array()); }
    toFloat64Array() { const m = this.__rc_m; return new Float64Array([m[0], m[1], 0, 0, m[2], m[3], 0, 0, 0, 0, 1, 0, m[4], m[5], 0, 1]); }
    toString() { return "matrix(" + this.__rc_m.join(", ") + ")"; }
  }
  class DOMMatrix extends DOMMatrixReadOnly {
    multiplySelf(o) { return this.__rc_set(this.multiply(o)); }
    preMultiplySelf(o) { return this.__rc_set(DOMMatrix.fromMatrix(o || {}).multiply(this)); }
    translateSelf(x, y) { return this.__rc_set(this.translate(x, y)); }
    scaleSelf(x, y) { return this.__rc_set(this.scale(x, y)); }
    rotateSelf(a) { return this.__rc_set(this.rotate(a)); }
    invertSelf() { return this.__rc_set(this.inverse()); }
    __rc_set(o) { for (let i = 0; i < 6; i++) this.__rc_m[i] = o.__rc_m[i]; return this; }
  }
  [["a", "m11"], ["b", "m12"], ["c", "m21"], ["d", "m22"], ["e", "m41"], ["f", "m42"]].forEach((names, i) => {
    for (const n of names) {
      const get = function () { return this.__rc_m[i]; };
      Object.defineProperty(DOMMatrixReadOnly.prototype, n, { get, enumerable: true, configurable: true });
      Object.defineProperty(DOMMatrix.prototype, n, { get, set(v) { this.__rc_m[i] = +v; }, enumerable: true, configurable: true });
    }
  });

  // An SVG path string, drawn into `p` (anything with path methods).
  function svgPath(d, p) {
    const t = String(d).match(/[a-z]|[-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?/gi) || [];
    let i = 0, cmd = "", x = 0, y = 0, sx = 0, sy = 0, lx = 0, ly = 0, last = "";
    const need = { m: 2, l: 2, h: 1, v: 1, c: 6, s: 4, q: 4, t: 2, a: 7, z: 0 };
    // Arc flags may be written without separators ("a1 1 0 011 1").
    const flag = () => { const s = t[i]; if (s === undefined) return 0; if (s.length > 1 && /^[01]/.test(s)) { t[i] = s.slice(1); return +s[0]; } i++; return +s; };
    while (i < t.length) {
      if (/[a-z]/i.test(t[i])) cmd = t[i++]; else if (!cmd || /z/i.test(cmd)) return;
      const c = cmd.toLowerCase(), rel = c === cmd, n = need[c];
      if (n === undefined) return;
      const a = [];
      if (c === "a") { a.push(+t[i], +t[i + 1], +t[i + 2]); i += 3; a.push(flag(), flag()); a.push(+t[i], +t[i + 1]); i += 2; }
      else for (let k = 0; k < n; k++) a.push(+t[i++]);
      if (a.some(v => !isFinite(v))) return;
      const ox = rel ? x : 0, oy = rel ? y : 0;
      if (c === "m") { x = sx = a[0] + ox; y = sy = a[1] + oy; p.moveTo(x, y); cmd = rel ? "l" : "L"; }
      else if (c === "l") { x = a[0] + ox; y = a[1] + oy; p.lineTo(x, y); }
      else if (c === "h") { x = a[0] + ox; p.lineTo(x, y); }
      else if (c === "v") { y = a[0] + oy; p.lineTo(x, y); }
      else if (c === "z") { p.closePath(); x = sx; y = sy; }
      else if (c === "c" || c === "s") {
        const f = c === "c" ? a : [...(/[cs]/.test(last) ? [2 * x - lx - ox, 2 * y - ly - oy] : [x - ox, y - oy]), ...a];
        p.bezierCurveTo(f[0] + ox, f[1] + oy, f[2] + ox, f[3] + oy, f[4] + ox, f[5] + oy);
        lx = f[2] + ox; ly = f[3] + oy; x = f[4] + ox; y = f[5] + oy;
      } else if (c === "q" || c === "t") {
        const f = c === "q" ? a : [...(/[qt]/.test(last) ? [2 * x - lx - ox, 2 * y - ly - oy] : [x - ox, y - oy]), ...a];
        p.quadraticCurveTo(f[0] + ox, f[1] + oy, f[2] + ox, f[3] + oy);
        lx = f[0] + ox; ly = f[1] + oy; x = f[2] + ox; y = f[3] + oy;
      } else if (c === "a") {
        const x2 = a[5] + ox, y2 = a[6] + oy;
        let rx = Math.abs(a[0]), ry = Math.abs(a[1]);
        if (!rx || !ry) p.lineTo(x2, y2);
        else if (x2 !== x || y2 !== y) {
          // Endpoint to centre form (SVG 1.1, F.6.5).
          const ph = a[2] * Math.PI / 180, cs = Math.cos(ph), sn = Math.sin(ph);
          const px = cs * (x - x2) / 2 + sn * (y - y2) / 2, py = -sn * (x - x2) / 2 + cs * (y - y2) / 2;
          const l = px * px / (rx * rx) + py * py / (ry * ry);
          if (l > 1) { rx *= Math.sqrt(l); ry *= Math.sqrt(l); }
          const den = rx * rx * py * py + ry * ry * px * px;
          const k = (a[3] === a[4] ? -1 : 1) * Math.sqrt(Math.max(0, (rx * rx * ry * ry - den) / den));
          const qx = k * rx * py / ry, qy = -k * ry * px / rx;
          const a0 = Math.atan2((py - qy) / ry, (px - qx) / rx), a1 = Math.atan2((-py - qy) / ry, (-px - qx) / rx);
          p.ellipse(cs * qx - sn * qy + (x + x2) / 2, sn * qx + cs * qy + (y + y2) / 2, rx, ry, ph, a0, a1, !a[4]);
        }
        x = x2; y = y2;
      }
      last = c;
    }
  }

  // Path building, shared by contexts and Path2D. `p` holds the numbers
  // for H.cv*, `m` the transform applied to new points.
  const PATH = {
    pt(s, x, y) { const m = s.m; return m ? [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]] : [x, y]; },
    move(s, x, y) { const q = PATH.pt(s, x, y); s.p.push(0, q[0], q[1]); s.at = s.start = q; },
    line(s, x, y) { if (!s.at) return PATH.move(s, x, y); PATH.open(s); const q = PATH.pt(s, x, y); s.p.push(1, q[0], q[1]); s.at = q; },
    // After closePath the next segment starts a new subpath there.
    open(s) { if (s.closed) { s.p.push(0, s.start[0], s.start[1]); s.closed = false; } },
    cubic(s, a, b, c, d, x, y) { if (!s.at) PATH.move(s, a, b); PATH.open(s); const p = PATH.pt(s, a, b), q = PATH.pt(s, c, d), r = PATH.pt(s, x, y); s.p.push(3, p[0], p[1], q[0], q[1], r[0], r[1]); s.at = r; },
    quad(s, a, b, x, y) { if (!s.at) PATH.move(s, a, b); PATH.open(s); const p = PATH.pt(s, a, b), r = PATH.pt(s, x, y); s.p.push(2, p[0], p[1], r[0], r[1]); s.at = r; },
    close(s) { if (s.at && !s.closed) { s.p.push(4); s.closed = true; s.at = s.start; } },
    ellipse(s, x, y, rx, ry, rot, a0, a1, ccw) {
      if (rx < 0 || ry < 0) throw new DOMException("The radius provided is negative.", "IndexSizeError");
      const T = Math.PI * 2;
      let sweep = a1 - a0;
      if (ccw ? -sweep >= T : sweep >= T) sweep = ccw ? -T : T;
      else { sweep %= T; if (ccw && sweep > 0) sweep -= T; else if (!ccw && sweep < 0) sweep += T; }
      const cs = Math.cos(rot), sn = Math.sin(rot);
      const at = (c, d) => [x + rx * c * cs - ry * d * sn, y + rx * c * sn + ry * d * cs];
      const p0 = at(Math.cos(a0), Math.sin(a0));
      if (s.at) PATH.line(s, p0[0], p0[1]); else PATH.move(s, p0[0], p0[1]);
      const n = Math.ceil(Math.abs(sweep) / (Math.PI / 2) - 1e-9), st = n ? sweep / n : 0, k = 4 / 3 * Math.tan(st / 4);
      for (let i = 0; i < n; i++) {
        const u = a0 + i * st, v = u + st, cu = Math.cos(u), su = Math.sin(u), cv = Math.cos(v), sv = Math.sin(v);
        PATH.cubic(s, ...at(cu - k * su, su + k * cu), ...at(cv + k * sv, sv - k * cv), ...at(cv, sv));
      }
    },
  };
  const fin = a => { for (const v of a) if (!isFinite(v)) return false; return true; };
  const PATH_METHODS = {
    moveTo(x, y) { x = +x; y = +y; const s = pathOf(this); if (fin([x, y])) { s.closed = false; PATH.move(s, x, y); } },
    lineTo(x, y) { x = +x; y = +y; if (fin([x, y])) PATH.line(pathOf(this), x, y); },
    bezierCurveTo(a, b, c, d, x, y) { const v = [+a, +b, +c, +d, +x, +y]; if (fin(v)) PATH.cubic(pathOf(this), ...v); },
    quadraticCurveTo(a, b, x, y) { const v = [+a, +b, +x, +y]; if (fin(v)) PATH.quad(pathOf(this), ...v); },
    closePath() { PATH.close(pathOf(this)); },
    rect(x, y, w, h) { x = +x; y = +y; w = +w; h = +h; if (!fin([x, y, w, h])) return; const s = pathOf(this); s.closed = false; PATH.move(s, x, y); PATH.line(s, x + w, y); PATH.line(s, x + w, y + h); PATH.line(s, x, y + h); PATH.close(s); },
    arc(x, y, r, a0, a1, ccw = false) { const v = [+x, +y, +r, +r, 0, +a0, +a1]; if (fin(v)) PATH.ellipse(pathOf(this), ...v, !!ccw); },
    ellipse(x, y, rx, ry, rot, a0, a1, ccw = false) { const v = [+x, +y, +rx, +ry, +rot, +a0, +a1]; if (fin(v)) PATH.ellipse(pathOf(this), ...v, !!ccw); },
    arcTo(x1, y1, x2, y2, r) {
      const v = [+x1, +y1, +x2, +y2, +r]; if (!fin(v)) return; [x1, y1, x2, y2, r] = v;
      if (r < 0) throw new DOMException("The radius provided is negative.", "IndexSizeError");
      const s = pathOf(this); if (!s.at) PATH.move(s, x1, y1);
      const i = s.m ? invert(s.m) : null, q = s.at, x0 = i ? i[0] * q[0] + i[2] * q[1] + i[4] : q[0], y0 = i ? i[1] * q[0] + i[3] * q[1] + i[5] : q[1];
      let ax = x0 - x1, ay = y0 - y1, bx = x2 - x1, by = y2 - y1; const la = Math.hypot(ax, ay), lb = Math.hypot(bx, by);
      const cross = ax * by - ay * bx;
      if (!la || !lb || !r || Math.abs(cross) < 1e-9 * la * lb) return PATH.line(s, x1, y1);
      ax /= la; ay /= la; bx /= lb; by /= lb;
      const half = Math.acos(Math.max(-1, Math.min(1, ax * bx + ay * by))) / 2, dist = r / Math.tan(half), cd = r / Math.sin(half), ml = Math.hypot(ax + bx, ay + by);
      const cx = x1 + (ax + bx) / ml * cd, cy = y1 + (ay + by) / ml * cd, tx = x1 + ax * dist, ty = y1 + ay * dist, ux = x1 + bx * dist, uy = y1 + by * dist;
      PATH.line(s, tx, ty); PATH.ellipse(s, cx, cy, r, r, 0, Math.atan2(ty - cy, tx - cx), Math.atan2(uy - cy, ux - cx), cross > 0);
    },
    roundRect(x, y, w, h, radii = 0) {
      x = +x; y = +y; w = +w; h = +h; if (!fin([x, y, w, h])) return;
      let r = (typeof radii === "object" && radii !== null && Symbol.iterator in radii ? [...radii] : [radii]).map(v => typeof v === "object" ? [+v.x || 0, +v.y || 0] : [+v, +v]);
      if (r.length < 1 || r.length > 4) throw new RangeError("roundRect: 1 to 4 radii expected");
      if (r.some(v => v[0] < 0 || v[1] < 0)) throw new RangeError("roundRect: negative radius");
      r = [r[0], r[1] || r[0], r[2] || r[0], r[3] || r[1] || r[0]];
      const W = Math.abs(w), Hh = Math.abs(h);
      const k = Math.min(1, W / (r[0][0] + r[1][0]) || 1, W / (r[3][0] + r[2][0]) || 1, Hh / (r[0][1] + r[3][1]) || 1, Hh / (r[1][1] + r[2][1]) || 1);
      r = r.map(v => [v[0] * k, v[1] * k]);
      const sx = Math.sign(w) || 1, sy = Math.sign(h) || 1, X = v => x + sx * v, Y = v => y + sy * v, c = 0.4477152502, s = pathOf(this);
      s.closed = false; PATH.move(s, X(r[0][0]), Y(0)); PATH.line(s, X(W - r[1][0]), Y(0));
      PATH.cubic(s, X(W - r[1][0] * c), Y(0), X(W), Y(r[1][1] * c), X(W), Y(r[1][1])); PATH.line(s, X(W), Y(Hh - r[2][1]));
      PATH.cubic(s, X(W), Y(Hh - r[2][1] * c), X(W - r[2][0] * c), Y(Hh), X(W - r[2][0]), Y(Hh)); PATH.line(s, X(r[3][0]), Y(Hh));
      PATH.cubic(s, X(r[3][0] * c), Y(Hh), X(0), Y(Hh - r[3][1] * c), X(0), Y(Hh - r[3][1])); PATH.line(s, X(0), Y(r[0][1]));
      PATH.cubic(s, X(0), Y(r[0][1] * c), X(r[0][0] * c), Y(0), X(r[0][0]), Y(0)); PATH.close(s);
    },
  };
  const pathOf = o => { const s = o.__rc_ctx || o.__rc_path; if (!s) throw new TypeError("Illegal invocation"); return s; };
  const hidden = (o, k, v) => Object.defineProperty(o, k, { value: v, writable: true, configurable: true });
  const pathPoints = (p, m) => { // the numbers of path `p` through matrix `m`
    if (!m) return p;
    const o = p.slice();
    for (let i = 0; i < o.length;) {
      const n = [1, 1, 2, 3, 0][o[i++]];
      for (let k = 0; k < n; k++, i += 2) { const x = o[i], y = o[i + 1]; o[i] = m[0] * x + m[2] * y + m[4]; o[i + 1] = m[1] * x + m[3] * y + m[5]; }
    }
    return o;
  };
  class Path2D {
    constructor(d) {
      hidden(this, "__rc_path", { p: [], m: null, at: null, start: null, closed: false });
      if (d instanceof Path2D) this.addPath(d); else if (d !== undefined) svgPath(d, this);
    }
    addPath(o, m) {
      const s = this.__rc_path, f = o.__rc_path;
      for (const v of pathPoints(f.p, m ? DOMMatrix.fromMatrix(m).__rc_m : null)) s.p.push(v);
      const go = q => q && (m ? (t => [t.x, t.y])(DOMMatrix.fromMatrix(m).transformPoint({ x: q[0], y: q[1] })) : q);
      if (f.at) { s.at = go(f.at); s.start = go(f.start); s.closed = f.closed; }
    }
  }
  for (const k of Object.keys(PATH_METHODS)) hidden(Path2D.prototype, k, PATH_METHODS[k]);

  class CanvasGradient {
    constructor(key, head) { if (key !== CV_KEY) illegal(); hidden(this, "__rc_g", { head, stops: [], flat: null }); }
    addColorStop(o, c) {
      o = +o; if (!(o >= 0 && o <= 1)) throw new DOMException("Offset out of range", "IndexSizeError");
      const v = cvColor(c); if (!v) throw new DOMException("Invalid color", "SyntaxError");
      this.__rc_g.stops.push(o, ...v); this.__rc_g.flat = null;
    }
  }
  class CanvasPattern {
    constructor(key, id) { if (key !== CV_KEY) illegal(); hidden(this, "__rc_pat", { id, m: [1, 0, 0, 1, 0, 0] }); }
    setTransform(m) { this.__rc_pat.m = DOMMatrix.fromMatrix(m || {}).__rc_m.slice(); }
  }
  class ImageData {
    constructor(a, w, h) {
      if (typeof a === "number") { if (!(a > 0 && w > 0)) throw new DOMException("Invalid size", "IndexSizeError"); this.__rc_init(new Uint8ClampedArray((a | 0) * (w | 0) * 4), a | 0, w | 0); return; }
      const n = a.length / 4 / w;
      if (n !== Math.floor(n) || (h !== undefined && h !== n)) throw new DOMException("Invalid size", "IndexSizeError");
      this.__rc_init(a, w, n);
    }
    __rc_init(data, width, height) { for (const [k, v] of [["data", data], ["width", width], ["height", height], ["colorSpace", "srgb"]]) Object.defineProperty(this, k, { value: v, enumerable: true, configurable: true }); }
  }
  class TextMetrics {
    constructor(key, v) { if (key !== CV_KEY) illegal(); Object.assign(this, v); }
  }
  // Offscreen canvases are numbered after the elements.
  let offId = 1 << 22;
  const offGone = typeof FinalizationRegistry === "function" ? new FinalizationRegistry(id => H.cvDrop(id)) : null;
  const newOff = (o, w, h) => { const id = ++offId; H.cvSize(id, w, h); if (offGone) offGone.register(o, id); return id; };
  // The drawing source behind an image argument: [id, is canvas, w, h], or
  // null if there is nothing to draw yet.
  function cvSource(i) {
    if (i instanceof HTMLCanvasElement) { toRead(i, i.__rc_id); return [i.__rc_id, true, i.width, i.height]; }
    if (i && i.__rc_off !== undefined) return i.__rc_off < 0 ? null : (toRead(i, i.__rc_off), [i.__rc_off, true, i.width, i.height]);
    if (i instanceof HTMLImageElement) {
      const st = H.imageState(i.__rc_id); if (st === 1) return null;
      const [w, h] = H.imageSize(i.__rc_id);
      if (!w || !h) { if (st === 3) throw new DOMException("The image is broken", "InvalidStateError"); return null; }
      return [i.__rc_id, false, w, h];
    }
    if (i instanceof HTMLElement) return null; // video frames stay in the media layer
    throw new TypeError("drawImage: argument is not an image source");
  }
  const CV_DEFAULTS = { alpha: 1, op: 0, m: null, lw: 1, cap: 0, join: 0, miter: 10, blur: 0, sx: 0, sy: 0, sc: [0, 0, 0, 0], smooth: true, q: "low", dashOff: 0, dash: [],
    fill: "#000000", fillV: [0, 0, 0, 0, 1], stroke: "#000000", strokeV: [0, 0, 0, 0, 1], font: "10px sans-serif", align: "start", base: "alphabetic", dir: "inherit", spacing: "0px", filter: "none" };
  const IDENT = [1, 0, 0, 1, 0, 0], EMPTY = new Float32Array(0);
  const cvState = s => new Float32Array([s.alpha, s.op, ...(s.m || IDENT), s.lw, s.cap, s.join, s.miter, s.blur, s.sx, s.sy, ...s.sc, s.smooth ? 1 : 0, s.dashOff, ...s.dash]);
  // The same for a context, kept until something in it changes.
  const stateOf = s => s.packed || (s.packed = cvState(s));
  const cvStyle = v => {
    if (v instanceof Float32Array) return v;
    if (Array.isArray(v)) return new Float32Array(v);
    if (v.__rc_g) { const g = v.__rc_g; return g.flat || (g.flat = g.stops.length ? new Float32Array([...g.head, ...g.stops]) : null); }
    return new Float32Array([4, v.__rc_pat.id, ...v.__rc_pat.m]);
  };
  const setStyle = (s, k, v) => {
    if (v instanceof CanvasGradient || v instanceof CanvasPattern) { s[k] = s[k + "V"] = v; return; }
    if (s[k] === v) return;
    const c = cvColor(v); if (c) { s[k + "V"] = new Float32Array([0, ...c]); s[k] = cvColorText(c); }
  };
  const ctx = o => { const s = o.__rc_ctx; if (!s) throw new TypeError("Illegal invocation"); return s; };
  const shapeArgs = (s, a, b) => a instanceof Path2D ? [pathPoints(a.__rc_path.p, s.m), b === "evenodd"] : [s.p, a === "evenodd"];
  const rectPath = (s, x, y, w, h) => { const t = { p: [], m: s.m, at: null }; PATH.move(t, x, y); PATH.line(t, x + w, y); PATH.line(t, x + w, y + h); PATH.line(t, x, y + h); PATH.close(t); return new Float32Array(t.p); };
  const drawText = (o, text, x, y, max, outline) => {
    const s = ctx(o); x = +x; y = +y; if (!fin([x, y])) return;
    text = String(text).replace(/[\t\n\f\r]/g, " "); if (!text) return;
    const v = cvStyle(outline ? s.strokeV : s.fillV); if (!v) return;
    const plain = max === undefined && s.base === "alphabetic" && (s.align === "left" || (s.align === "start" && s.dir !== "rtl"));
    const m = plain ? [0, 0, 0, 0, 0] : H.cvMeasure(s.font, text, false); let k = 1;
    if (max !== undefined) { max = +max; if (!(max > 0)) return; if (m[0] > max) k = max / m[0]; }
    const w = m[0] * k, rtl = s.dir === "rtl", al = s.align;
    if (al === "center") x -= w / 2; else if (al === "right" || al === (rtl ? "start" : "end")) x -= w;
    y += { top: m[3], hanging: m[3] * 0.8, middle: (m[3] - m[4]) / 2, ideographic: -m[4], bottom: -m[4] }[s.base] || 0;
    H.cvText(s.id, text, s.font, new Float32Array([x, y, k]), outline, v, stateOf(s));
  };
  const CTX_METHODS = {
    save() { const s = ctx(this); if (s.stack.length > 4000) return; const c = {}; for (const k in CV_DEFAULTS) c[k] = s[k]; s.stack.push(c); H.cvSave(s.id); },
    restore() { const s = ctx(this), c = s.stack.pop(); if (c) { Object.assign(s, c); s.packed = null; H.cvRestore(s.id); } },
    reset() { cvReset(ctx(this)); },
    beginPath() { const s = ctx(this); s.p = []; s.at = s.start = null; s.closed = false; },
    fill(a, b) { const s = ctx(this), [p, eo] = shapeArgs(s, a, b), v = cvStyle(s.fillV); if (p.length && v) H.cvFill(s.id, new Float32Array(p), eo, v, stateOf(s)); },
    stroke(a) { const s = ctx(this), [p] = shapeArgs(s, a), v = cvStyle(s.strokeV); if (p.length && v) H.cvStroke(s.id, new Float32Array(p), v, stateOf(s)); },
    clip(a, b) { const s = ctx(this), [p, eo] = shapeArgs(s, a, b); H.cvClip(s.id, new Float32Array(p), eo); },
    isPointInPath(a, x, y, r) { const s = ctx(this); if (!(a instanceof Path2D)) { r = y; y = x; x = a; a = undefined; } const [p] = shapeArgs(s, a); return p.length > 0 && fin([+x, +y]) && H.cvHit(new Float32Array(p), r === "evenodd", +x, +y, EMPTY); },
    isPointInStroke(a, x, y) { const s = ctx(this); if (!(a instanceof Path2D)) { y = x; x = a; a = undefined; } const [p] = shapeArgs(s, a); return p.length > 0 && fin([+x, +y]) && H.cvHit(new Float32Array(p), false, +x, +y, stateOf(s)); },
    fillRect(x, y, w, h) { const s = ctx(this), a = [+x, +y, +w, +h], v = cvStyle(s.fillV); if (fin(a) && a[2] && a[3] && v) H.cvFill(s.id, rectPath(s, ...a), false, v, stateOf(s)); },
    strokeRect(x, y, w, h) { const s = ctx(this), a = [+x, +y, +w, +h], v = cvStyle(s.strokeV); if (fin(a) && (a[2] || a[3]) && v) H.cvStroke(s.id, rectPath(s, ...a), v, stateOf(s)); },
    clearRect(x, y, w, h) { const s = ctx(this), a = [+x, +y, +w, +h]; if (fin(a) && a[2] && a[3]) H.cvFill(s.id, rectPath(s, ...a), false, new Float32Array([0, 0, 0, 0, 1]), cvState({ ...CV_DEFAULTS, op: 26 })); },
    fillText(t, x, y, max) { drawText(this, t, x, y, max, false); },
    strokeText(t, x, y, max) { drawText(this, t, x, y, max, true); },
    measureText(t) {
      const s = ctx(this), m = H.cvMeasure(s.font, String(t), true), up = { top: m[3], hanging: m[3] * 0.8, middle: (m[3] - m[4]) / 2, ideographic: -m[4], bottom: -m[4] }[s.base] || 0;
      const off = s.align === "center" ? m[0] / 2 : s.align === "right" || s.align === (s.dir === "rtl" ? "start" : "end") ? m[0] : 0;
      return new TextMetrics(CV_KEY, { width: m[0], actualBoundingBoxLeft: m[5] + off, actualBoundingBoxRight: m[6] - off, fontBoundingBoxAscent: m[3] - up, fontBoundingBoxDescent: m[4] + up,
        actualBoundingBoxAscent: m[2] - up, actualBoundingBoxDescent: m[1] + up, emHeightAscent: m[3] - up, emHeightDescent: m[4] + up, hangingBaseline: m[3] * 0.8 - up, alphabeticBaseline: -up, ideographicBaseline: -m[4] - up });
    },
    drawImage(i, ...a) {
      const s = ctx(this), f = cvSource(i); a = a.map(Number);
      if (a.length !== 2 && a.length !== 4 && a.length !== 8) throw new TypeError("drawImage: wrong number of arguments");
      if (!f || !fin(a)) return;
      const r = a.length === 8 ? a : [0, 0, f[2], f[3], a[0], a[1], a.length === 4 ? a[2] : f[2], a.length === 4 ? a[3] : f[3]];
      H.cvDraw(s.id, f[0], f[1], new Float32Array(r), stateOf(s));
    },
    createLinearGradient(a, b, c, d) { return new CanvasGradient(CV_KEY, [1, +a, +b, +c, +d]); },
    createRadialGradient(a, b, r, c, d, q) { if (+r < 0 || +q < 0) throw new DOMException("The radius provided is negative.", "IndexSizeError"); return new CanvasGradient(CV_KEY, [2, +a, +b, +r, +c, +d, +q]); },
    createConicGradient(a, x, y) { return new CanvasGradient(CV_KEY, [3, +a, +x, +y]); },
    createPattern(i, rep) {
      const f = cvSource(i); if (!f) return null;
      const p = new CanvasPattern(CV_KEY, 0), id = newOff(p, f[2], f[3]); p.__rc_pat.id = id;
      H.cvDraw(id, f[0], f[1], new Float32Array([0, 0, f[2], f[3], 0, 0, f[2], f[3]]), cvState(CV_DEFAULTS));
      return p;
    },
    createImageData(w, h) { return typeof w === "object" ? new ImageData(w.width, w.height) : new ImageData(Math.abs(w) | 0, Math.abs(h) | 0); },
    getImageData(x, y, w, h) {
      H.used("canvas");
      const s = ctx(this); x |= 0; y |= 0; w |= 0; h |= 0;
      if (!w || !h) throw new DOMException("The source width or height is 0.", "IndexSizeError");
      if (w < 0) { x += w; w = -w; } if (h < 0) { y += h; h = -h; }
      if (!H.cvReadable(s.id)) throw new DOMException("The operation is insecure.", "SecurityError");
      const b = H.cvGet(s.id, x, y, w, h);
      return new ImageData(b.byteLength ? new Uint8ClampedArray(b) : new Uint8ClampedArray(w * h * 4), w, h);
    },
    putImageData(d, x, y, a = 0, b = 0, w = d.width, h = d.height) {
      const s = ctx(this); if (w < 0) { a += w; w = -w; } if (h < 0) { b += h; h = -h; }
      H.cvPut(s.id, new Uint8Array(d.data.buffer, d.data.byteOffset, d.data.byteLength), d.width, d.height, x | 0, y | 0, [a | 0, b | 0, w | 0, h | 0]);
    },
    scale(x, y) { const s = ctx(this), v = [+x, 0, 0, +y, 0, 0]; s.packed = null; if (fin(v)) s.m = mul(s.m || IDENT, v); },
    rotate(a) { const s = ctx(this); s.packed = null; a = +a; if (isFinite(a)) { const c = Math.cos(a), n = Math.sin(a); s.m = mul(s.m || IDENT, [c, n, -n, c, 0, 0]); } },
    translate(x, y) { const s = ctx(this), v = [1, 0, 0, 1, +x, +y]; s.packed = null; if (fin(v)) s.m = mul(s.m || IDENT, v); },
    transform(a, b, c, d, e, f) { const s = ctx(this), v = [+a, +b, +c, +d, +e, +f]; s.packed = null; if (fin(v)) s.m = mul(s.m || IDENT, v); },
    setTransform(a, b, c, d, e, f) { const s = ctx(this), v = arguments.length < 6 ? DOMMatrix.fromMatrix(a || {}).__rc_m.slice() : [+a, +b, +c, +d, +e, +f]; s.packed = null; if (fin(v)) s.m = v; },
    resetTransform() { const s = ctx(this); s.m = s.packed = null; },
    getTransform() { return new DOMMatrix((ctx(this).m || IDENT).slice()); },
    setLineDash(l) { l = Array.from(l, Number); if (!l.every(v => v >= 0 && isFinite(v))) return; if (l.length % 2) l = l.concat(l); const s = ctx(this); s.packed = null; s.dash = l.some(v => v > 0) ? l : []; },
    getLineDash() { return ctx(this).dash.slice(); },
    getContextAttributes() { return { alpha: true, desynchronized: false, colorSpace: "srgb", willReadFrequently: false }; },
    drawFocusIfNeeded() {}, scrollPathIntoView() {}, isContextLost() { return false; },
  };
  const num = (k, ok) => [s => s[k], (s, v) => { v = +v; if (isFinite(v) && ok(v)) s[k] = v; }];
  const word = (k, list) => [s => list[s[k]], (s, v) => { const i = list.indexOf(v); if (i >= 0) s[k] = i; }];
  const text = (k, list) => [s => s[k], (s, v) => { if (!list || list.includes(v)) s[k] = String(v); }];
  const CTX_PROPS = {
    globalAlpha: num("alpha", v => v >= 0 && v <= 1), globalCompositeOperation: word("op", CV_OPS),
    fillStyle: [s => s.fill, (s, v) => setStyle(s, "fill", v)], strokeStyle: [s => s.stroke, (s, v) => setStyle(s, "stroke", v)],
    lineWidth: num("lw", v => v > 0), lineCap: word("cap", CV_CAPS), lineJoin: word("join", CV_JOINS), miterLimit: num("miter", v => v > 0), lineDashOffset: num("dashOff", () => true),
    shadowBlur: num("blur", v => v >= 0), shadowOffsetX: num("sx", () => true), shadowOffsetY: num("sy", () => true),
    shadowColor: [s => cvColorText(s.sc), (s, v) => { const c = cvColor(v); if (c) s.sc = c; }],
    imageSmoothingEnabled: [s => s.smooth, (s, v) => { s.smooth = !!v; }], imageSmoothingQuality: text("q", ["low", "medium", "high"]),
    font: [s => s.font, (s, v) => { v = String(v); if (v !== s.font && H.cvFont(v)) s.font = v; }],
    textAlign: text("align", ["start", "end", "left", "right", "center"]), textBaseline: text("base", ["top", "hanging", "middle", "alphabetic", "ideographic", "bottom"]),
    direction: text("dir", ["ltr", "rtl", "inherit"]), letterSpacing: text("spacing"), filter: text("filter"),
  };
  const cvReset = s => { Object.assign(s, CV_DEFAULTS, { packed: null, stack: [], p: [], at: null, start: null, closed: false }); H.cvSize(s.id, s.canvas.width, s.canvas.height); };
  const fillCtx = C => {
    for (const k of Object.keys(PATH_METHODS)) hidden(C.prototype, k, PATH_METHODS[k]);
    for (const k of Object.keys(CTX_METHODS)) hidden(C.prototype, k, CTX_METHODS[k]);
    for (const k of Object.keys(CTX_PROPS)) Object.defineProperty(C.prototype, k, { get() { return CTX_PROPS[k][0](ctx(this)); }, set(v) { const s = ctx(this); if (k !== "fillStyle" && k !== "strokeStyle") s.packed = null; CTX_PROPS[k][1](s, v); }, enumerable: true, configurable: true });
    Object.defineProperty(C.prototype, "canvas", { get() { return ctx(this).canvas; }, enumerable: true, configurable: true });
  };
  class CanvasRenderingContext2D { constructor(key, canvas, id) { if (key !== CV_KEY) illegal(); hidden(this, "__rc_ctx", { id, canvas }); cvReset(this.__rc_ctx); } }
  class OffscreenCanvasRenderingContext2D { constructor(key, canvas, id) { if (key !== CV_KEY) illegal(); hidden(this, "__rc_ctx", { id, canvas }); cvReset(this.__rc_ctx); } }
  fillCtx(CanvasRenderingContext2D); fillCtx(OffscreenCanvasRenderingContext2D);

  const CTX2D = new WeakMap();
  const ctxOf = (el, make) => { let c = CTX2D.get(el); if (!c && make) { c = new CanvasRenderingContext2D(CV_KEY, el, el.__rc_id); CTX2D.set(el, c); } return c; };
  const pngBytes = (id, w, h) => {
    if (!H.cvReadable(id)) throw new DOMException("The operation is insecure.", "SecurityError");
    return w && h ? new Uint8Array(H.cvPng(id)) : new Uint8Array(0);
  };
  // WebGL: js/webgl.js is evaluated the first time a page touches it.
  let GL = null;
  const GL_NAMES = ["WebGLRenderingContext", "WebGL2RenderingContext", "WebGLActiveInfo", "WebGLBuffer", "WebGLContextEvent", "WebGLFramebuffer", "WebGLObject", "WebGLProgram", "WebGLQuery",
    "WebGLRenderbuffer", "WebGLSampler", "WebGLShader", "WebGLShaderPrecisionFormat", "WebGLSync", "WebGLTexture", "WebGLTransformFeedback", "WebGLUniformLocation", "WebGLVertexArrayObject"];
  function loadGl() {
    if (GL) return GL;
    GL = new Function("H", "P", H.glScript())(H, { G, hidden, illegal, DOMException, Event, cvSource, setTimeout });
    for (const n of GL_NAMES) { markNatives(GL.classes[n]); if (Object.getOwnPropertyDescriptor(G, n)?.get) Object.defineProperty(G, n, { value: GL.classes[n], writable: true, enumerable: false, configurable: true }); }
    return GL;
  }
  const lazyGl = () => {
    for (const n of GL_NAMES) if (n === "WebGLObject" || !H.glScript) delete G[n];
      else Object.defineProperty(G, n, { get() { return loadGl().classes[n]; }, set(v) { Object.defineProperty(G, n, { value: v, writable: true, enumerable: false, configurable: true }); }, enumerable: false, configurable: true });
  };
  // WebGPU: js/webgpu.js, in the same way. Only over secure connections.
  let GPU = null;
  const GPU_NAMES = ("GPU GPUAdapter GPUAdapterInfo GPUBindGroup GPUBindGroupLayout GPUBuffer GPUBufferUsage GPUCanvasContext GPUColorWrite GPUCommandBuffer GPUCommandEncoder GPUCompilationInfo GPUCompilationMessage "
    + "GPUComputePassEncoder GPUComputePipeline GPUDevice GPUDeviceLostInfo GPUError GPUInternalError GPUMapMode GPUOutOfMemoryError GPUPipelineError GPUPipelineLayout GPUQuerySet GPUQueue GPURenderBundle "
    + "GPURenderBundleEncoder GPURenderPassEncoder GPURenderPipeline GPUSampler GPUShaderModule GPUShaderStage GPUSupportedFeatures GPUSupportedLimits GPUTexture GPUTextureUsage GPUTextureView GPUUncapturedErrorEvent GPUValidationError WGSLLanguageFeatures").split(" ");
  function loadGpu() {
    if (GPU) return GPU;
    GPU = new Function("H", "P", H.gpuScript())(H, { G, hidden, illegal, DOMException, Event, EventTarget, cvSource, setTimeout, permit, warn: t => consoleImpl.warn(t) });
    for (const n of Object.keys(GPU.classes)) markNatives(GPU.classes[n]);
    return GPU;
  }
  const lazyGpu = () => {
    if (!H.gpuScript || !G.isSecureContext) return;
    for (const n of GPU_NAMES) Object.defineProperty(G, n, { get() { const g = loadGpu(); return g.classes[n] || g.consts[n]; }, set(v) { Object.defineProperty(G, n, { value: v, writable: true, enumerable: false, configurable: true }); }, enumerable: false, configurable: true });
    Object.defineProperty(Object.getPrototypeOf(G.navigator), "gpu", { get() { return loadGpu().gpu; }, enumerable: true, configurable: true });
  };
  // WebXR: js/webxr.js. Drawn with WebGL.
  let XR = null;
  const loadXr = () => {
    if (XR) return XR;
    XR = new Function("H", "P", H.xrScript())(H, { G, hidden, illegal, DOMException, Event, EventTarget, DOMPointReadOnly: G.DOMPointReadOnly, permit, permissionState });
    for (const n of Object.keys(XR.classes)) markNatives(XR.classes[n]);
    return XR;
  };
  const lazyXr = () => {
    if (!H.xrScript || !G.isSecureContext) return;
    for (const n of "XRFrame XRInputSourceArray XRPose XRReferenceSpace XRRenderState XRRigidTransform XRSession XRSessionEvent XRSpace XRSystem XRView XRViewerPose XRViewport XRWebGLLayer".split(" "))
      Object.defineProperty(G, n, { get() { return loadXr().classes[n]; }, set(v) { Object.defineProperty(G, n, { value: v, writable: true, enumerable: false, configurable: true }); }, enumerable: false, configurable: true });
    Object.defineProperty(Object.getPrototypeOf(G.navigator), "xr", { get() { return loadXr().xr; }, enumerable: true, configurable: true });
  };
  const GLCTX = new WeakMap();
  const glOf = (el, id, kind, o) => {
    if (kind === "webgpu") {
      if (!H.gpuScript || !G.isSecureContext || !(el instanceof HTMLCanvasElement)) return null;
      const c = GLCTX.get(el); if (c) return c.gpu ? c.gl : null;
      const gl = loadGpu().context(el, id); GLCTX.set(el, { version: 0, gpu: true, gl }); return gl;
    }
    const version = kind === "webgl2" ? 2 : kind === "webgl" || kind === "experimental-webgl" ? 1 : 0, c = GLCTX.get(el);
    if (!version || !H.glScript) return null;
    if (c) return c.version === version ? c.gl : null;
    const gl = loadGl().create(el, id, version, o); if (gl) GLCTX.set(el, { version, gl }); return gl;
  };
  // Make a canvas' pixels available to H.cv* (and give it some).
  const toRead = (el, id) => { if (GLCTX.has(el)) H.glCopy(id); else if (el instanceof HTMLCanvasElement) ctxOf(el, true); };
  const side = (v, d) => { const n = parseInt(v, 10); return n >= 0 ? n : d; };
  const cvResize = el => { const c = CTX2D.get(el), g = GLCTX.get(el); if (c) cvReset(c.__rc_ctx); if (g && !g.gpu) GL.resize(g.gl); };
  class HTMLCanvasElement extends HTMLElement {
    getContext(kind, o) { kind = String(kind); return kind === "2d" ? GLCTX.has(this) ? null : ctxOf(this, true) : CTX2D.has(this) ? null : glOf(this, this.__rc_id, kind, o); }
    toBlob(cb) { H.used("canvas"); toRead(this, this.__rc_id); const b = pngBytes(this.__rc_id, this.width, this.height); setTimeout(() => cb(b.length ? new Blob([b], { type: "image/png" }) : null), 0); }
    captureStream() { return null; }
    transferControlToOffscreen() { throw new DOMException("not supported", "NotSupportedError"); }
    toDataURL() {
      H.used("canvas");
      toRead(this, this.__rc_id); const b = pngBytes(this.__rc_id, this.width, this.height); if (!b.length) return "data:,";
      let s = ""; for (let i = 0; i < b.length; i += 8192) s += String.fromCharCode.apply(null, b.subarray(i, i + 8192));
      return "data:image/png;base64," + btoa(s);
    }
    // Setting either side, even to the same value, clears the canvas.
    get width() { return side(this.getAttribute("width"), 300); } set width(v) { this.setAttribute("width", side(v, 300)); cvResize(this); }
    get height() { return side(this.getAttribute("height"), 150); } set height(v) { this.setAttribute("height", side(v, 150)); cvResize(this); }
  }
  class OffscreenCanvas extends EventTarget {
    constructor(w, h) { super(); hidden(this, "__rc_dim", [side(w, 0), side(h, 0)]); hidden(this, "__rc_off", newOff(this, ...this.__rc_dim)); hidden(this, "__rc_c", null); }
    getContext(kind, o) { kind = String(kind); if (kind !== "2d") return this.__rc_c ? null : glOf(this, this.__rc_off, kind, o); if (GLCTX.has(this)) return null; if (!this.__rc_c) this.__rc_c = new OffscreenCanvasRenderingContext2D(CV_KEY, this, this.__rc_off); return this.__rc_c; }
    get width() { return this.__rc_dim[0]; } set width(v) { this.__rc_dim[0] = side(v, 0); this.__rc_size(); }
    get height() { return this.__rc_dim[1]; } set height(v) { this.__rc_dim[1] = side(v, 0); this.__rc_size(); }
    __rc_size() { if (GLCTX.has(this)) return GL.resize(GLCTX.get(this).gl); if (this.__rc_c) cvReset(this.__rc_c.__rc_ctx); else H.cvSize(this.__rc_off, ...this.__rc_dim); }
    convertToBlob() { try { toRead(this, this.__rc_off); return Promise.resolve(new Blob([pngBytes(this.__rc_off, ...this.__rc_dim)], { type: "image/png" })); } catch (e) { return Promise.reject(e); } }
    transferToImageBitmap() { toRead(this, this.__rc_off); const b = bitmapOf([this.__rc_off, true, this.width, this.height], 0, 0, this.width, this.height); this.__rc_size(); return b; }
  }
  class ImageBitmap {
    constructor(key, w, h) { if (key !== CV_KEY) illegal(); hidden(this, "__rc_dim", [w, h]); hidden(this, "__rc_off", newOff(this, w, h)); }
    get width() { return this.__rc_dim[0]; } get height() { return this.__rc_dim[1]; }
    close() { H.cvDrop(this.__rc_off); this.__rc_dim = [0, 0]; this.__rc_off = -1; }
  }
  const bitmapOf = (f, x, y, w, h, dw = w, dh = h) => {
    const b = new ImageBitmap(CV_KEY, dw, dh);
    H.cvDraw(b.__rc_off, f[0], f[1], new Float32Array([x, y, w, h, 0, 0, dw, dh]), cvState(CV_DEFAULTS));
    return b;
  };
  async function createImageBitmap(src, ...a) {
    const bad = () => new DOMException("The object is in an invalid state.", "InvalidStateError");
    const o = typeof a[a.length - 1] === "object" ? a.pop() || {} : {};
    let f, tmp = null;
    if (src instanceof ImageData) {
      tmp = new ImageBitmap(CV_KEY, src.width, src.height);
      H.cvPut(tmp.__rc_off, new Uint8Array(src.data.buffer, src.data.byteOffset, src.data.byteLength), src.width, src.height, 0, 0, [0, 0, src.width, src.height]);
      f = [tmp.__rc_off, true, src.width, src.height];
    } else if (src instanceof Blob) {
      const url = URL.createObjectURL(src), img = DOC.createElement("img");
      try { await new Promise((ok, no) => { img.onload = ok; img.onerror = () => no(bad()); img.src = url; }); f = cvSource(img); } finally { URL.revokeObjectURL(url); }
    } else f = cvSource(src);
    if (!f) throw bad();
    const [x, y, w, h] = a.length >= 4 ? a.map(Number) : [0, 0, f[2], f[3]];
    return bitmapOf(f, x, y, w, h, o.resizeWidth || (o.resizeHeight ? Math.round(w * o.resizeHeight / h) : w), o.resizeHeight || (o.resizeWidth ? Math.round(h * o.resizeWidth / w) : h));
  }
  // Media elements: the real implementation (js/media.js) is evaluated the
  // first time a page uses one, so pages without media don't carry it.
  class HTMLMediaElement extends HTMLElement {}
  let MEDIA = null, mediaLoading = false;
  const NATIVE = new WeakSet();
  const realToString = Function.prototype.toString;
  const nativeToString = function toString() {
    if (NATIVE.has(this)) return "function " + (typeof this.name === "string" ? this.name.replace(/^[gs]et /, "") : "") + "() {\n    [native code]\n}";
    if (this === null || this === undefined) throw new TypeError("can't convert " + this + " to object");
    if (typeof this !== "function") throw new TypeError("Function.prototype.toString called on incompatible object");
    const src = realToString.call(this);
    // Bound functions print without their name in Firefox.
    if (src.startsWith("function bound ") && src.endsWith("[native code]\n}")) return "function() {\n    [native code]\n}";
    return src;
  };
  NATIVE.add(nativeToString);
  // For functions put in place of others (js/scriptlets.js).
  H.hookNative = f => { NATIVE.add(f); return f; };
  Object.defineProperty(Function.prototype, "toString", { value: nativeToString, writable: true, configurable: true, enumerable: false });
  function markNatives(root) {
    const seen = new Set();
    const visit = (o, depth) => {
      if (o === null || (typeof o !== "object" && typeof o !== "function") || depth > 4 || seen.has(o)) return;
      seen.add(o);
      if (typeof o === "function") {
        let src = "";
        try { src = realToString.call(o); } catch (e) {}
        if (src.indexOf("[native code]") < 0) {
          NATIVE.add(o);
          const p = o.prototype;
          if (p && typeof p === "object" && /^[A-Z]/.test(o.name) && !Object.prototype.hasOwnProperty.call(p, Symbol.toStringTag)) {
            try { Object.defineProperty(p, Symbol.toStringTag, { value: o.name, configurable: true }); } catch (e) {}
          }
        }
      }
      let keys;
      try { keys = Reflect.ownKeys(o); } catch (e) { return; }
      for (const k of keys) {
        let d;
        try { d = Object.getOwnPropertyDescriptor(o, k); } catch (e) { continue; }
        if (!d) continue;
        if (d.get) visit(d.get, depth + 1);
        if (d.set) visit(d.set, depth + 1);
        if ("value" in d) visit(d.value, depth + 1);
      }
    };
    visit(root, 0);
  }
  function loadMedia() {
    if (MEDIA) return MEDIA;
    if (mediaLoading) throw new Error("media layer failed to load");
    mediaLoading = true;
    MEDIA = new Function("H", "P", H.mediaScript())(H, {
      G, wrap, Event, EventTarget, DOMException, BLOB_URLS, Blob, reportError, HTMLMediaElement,
      get HTMLVideoElement() { return HTMLVideoElement; }, requestAnimationFrame, cancelAnimationFrame,
    });
    markNatives(MEDIA);
    if (SHAPED) {
      shapeInterfaces(["HTMLMediaElement", "HTMLVideoElement", "HTMLAudioElement"]);
      for (const n of ["HTMLMediaElement", "HTMLVideoElement", "HTMLAudioElement"]) markNatives(G[n].prototype);
    }
    return MEDIA;
  }
  const MEDIA_PROPS = ["src", "srcObject", "currentSrc", "currentTime", "duration", "paused", "ended", "seeking", "readyState",
    "networkState", "volume", "muted", "defaultMuted", "playbackRate", "defaultPlaybackRate", "buffered", "seekable", "played",
    "error", "autoplay", "loop", "controls", "preload", "crossOrigin", "textTracks", "preservesPitch", "sinkId", "mediaKeys"];
  const MEDIA_METHODS = ["play", "pause", "load", "canPlayType", "fastSeek", "addTextTrack", "setSinkId", "setMediaKeys", "captureStream"];
  function lazyMembers(C, props, methods) {
    for (const k of props) {
      Object.defineProperty(C.prototype, k, {
        get() { loadMedia(); return this[k]; },
        set(v) { loadMedia(); this[k] = v; },
        configurable: true, enumerable: true,
      });
    }
    for (const k of methods) {
      Object.defineProperty(C.prototype, k, {
        value: function (...a) { loadMedia(); return this[k](...a); },
        writable: true, configurable: true, enumerable: true,
      });
    }
  }
  lazyMembers(HTMLMediaElement, MEDIA_PROPS, MEDIA_METHODS);
  ["NETWORK_EMPTY", "NETWORK_IDLE", "NETWORK_LOADING", "NETWORK_NO_SOURCE"].forEach((k, i) => { HTMLMediaElement[k] = i; HTMLMediaElement.prototype[k] = i; });
  ["HAVE_NOTHING", "HAVE_METADATA", "HAVE_CURRENT_DATA", "HAVE_FUTURE_DATA", "HAVE_ENOUGH_DATA"].forEach((k, i) => { HTMLMediaElement[k] = i; HTMLMediaElement.prototype[k] = i; });
  class HTMLDialogElement extends HTMLElement {
    get open() { return this.hasAttribute("open"); } set open(v) { if (v) this.setAttribute("open", ""); else this.removeAttribute("open"); }
    show() { this.open = true; }
    showModal() {
      if (this.hasAttribute("open") && MODALS.includes(this)) return;
      if (this.hasAttribute("open")) throw new DOMException("Dialog is already open", "InvalidStateError");
      if (!this.isConnected) throw new DOMException("Dialog is not connected", "InvalidStateError");
      this.setAttribute("open", "");
      MODALS.push(this);
      H.setTopLayer(this.__rc_id, true, true);
      const f = this.querySelector("[autofocus]") || this.querySelector("button, input:not([type=hidden]), select, textarea, a[href], [tabindex]");
      if (f && f.focus) f.focus();
    }
    close(r) {
      if (!this.hasAttribute("open")) return;
      this.removeAttribute("open");
      const i = MODALS.indexOf(this);
      if (i >= 0) { MODALS.splice(i, 1); H.setTopLayer(this.__rc_id, true, false); }
      if (r !== undefined) this.returnValue = String(r);
      setTimeout(() => this.dispatchEvent(new Event("close")), 0);
    }
    requestClose(r) { if (this.hasAttribute("open") && this.dispatchEvent(new Event("cancel", { cancelable: true }))) this.close(r); }
  }
  class HTMLDetailsElement extends HTMLElement { get open() { return this.hasAttribute("open"); } set open(v) { if (v) this.setAttribute("open", ""); else this.removeAttribute("open"); } }
  class HTMLBodyElement extends HTMLElement {}
  class HTMLHeadElement extends HTMLElement {}
  class HTMLHtmlElement extends HTMLElement {}
  class HTMLDivElement extends HTMLElement {}
  class HTMLSpanElement extends HTMLElement {}
  class HTMLParagraphElement extends HTMLElement {}
  class HTMLMetaElement extends HTMLElement { get content() { return this.getAttribute("content") || ""; } set content(v) { this.setAttribute("content", v); } get name() { return this.getAttribute("name") || ""; } set name(v) { this.setAttribute("name", v); } get httpEquiv() { return this.getAttribute("http-equiv") || ""; } set httpEquiv(v) { this.setAttribute("http-equiv", v); } }
  class HTMLLabelElement extends HTMLElement { get htmlFor() { return this.getAttribute("for") || ""; } set htmlFor(v) { this.setAttribute("for", v); } get control() { const f = this.htmlFor; return f ? DOC.getElementById(f) : this.querySelector("input,select,textarea"); } }
  class HTMLUListElement extends HTMLElement {}
  class HTMLOListElement extends HTMLElement {}
  class HTMLLIElement extends HTMLElement {}
  // Tables: rows and cells by index.
  const kidsNamed = (el, ...names) => el.children.filter(c => names.includes(c.localName));
  const newEl = n => DOC.createElement(n);
  const nodeList = a => NodeList.from(a);
  // Insert `el` into `host` before the `i`th of `list` (-1: at the end).
  const insertAt = (host, list, i, el, what) => {
    i = i === undefined ? -1 : i | 0;
    if (i < -1 || i > list.length) throw new DOMException(what + ": the index " + i + " is outside the table", "IndexSizeError");
    if (i === -1 || i === list.length) host.appendChild(el); else list[i].parentNode.insertBefore(el, list[i]);
    return el;
  };
  const deleteAt = (list, i, what) => {
    i |= 0;
    if (i < -1 || i >= list.length) throw new DOMException(what + ": the index " + i + " is outside the table", "IndexSizeError");
    const el = i === -1 ? list[list.length - 1] : list[i];
    if (el) el.remove();
  };
  class HTMLTableSectionElement extends HTMLElement {
    get rows() { return nodeList(kidsNamed(this, "tr")); }
    insertRow(i) { return insertAt(this, kidsNamed(this, "tr"), i, newEl("tr"), "insertRow"); }
    deleteRow(i) { deleteAt(kidsNamed(this, "tr"), i, "deleteRow"); }
  }
  class HTMLTableElement extends HTMLElement {
    // Head rows, then body rows, then foot rows.
    get rows() {
      const of = n => kidsNamed(this, n).flatMap(s => kidsNamed(s, "tr"));
      return nodeList([...of("thead"), ...this.children.flatMap(c => c.localName === "tr" ? [c] : c.localName === "tbody" ? kidsNamed(c, "tr") : []), ...of("tfoot")]);
    }
    get tBodies() { return nodeList(kidsNamed(this, "tbody")); }
    get tHead() { return kidsNamed(this, "thead")[0] || null; }
    set tHead(v) { this.deleteTHead(); if (v) this.insertBefore(v, this.children.find(c => c.localName !== "caption" && c.localName !== "colgroup") || null); }
    get tFoot() { return kidsNamed(this, "tfoot")[0] || null; }
    set tFoot(v) { this.deleteTFoot(); if (v) this.appendChild(v); }
    get caption() { return kidsNamed(this, "caption")[0] || null; }
    set caption(v) { this.deleteCaption(); if (v) this.insertBefore(v, this.firstChild); }
    createTHead() { if (!this.tHead) this.tHead = newEl("thead"); return this.tHead; }
    createTFoot() { if (!this.tFoot) this.tFoot = newEl("tfoot"); return this.tFoot; }
    createCaption() { if (!this.caption) this.caption = newEl("caption"); return this.caption; }
    createTBody() { const b = kidsNamed(this, "tbody"), el = newEl("tbody"); this.insertBefore(el, b.length ? b[b.length - 1].nextSibling : null); return el; }
    deleteTHead() { const e = this.tHead; if (e) e.remove(); }
    deleteTFoot() { const e = this.tFoot; if (e) e.remove(); }
    deleteCaption() { const e = this.caption; if (e) e.remove(); }
    insertRow(i) {
      const rows = this.rows, b = kidsNamed(this, "tbody");
      const host = rows.length ? rows[rows.length - 1].parentNode : b.length ? b[b.length - 1] : this.createTBody();
      return insertAt(host, rows, i, newEl("tr"), "insertRow");
    }
    deleteRow(i) { deleteAt(this.rows, i, "deleteRow"); }
  }
  class HTMLTableRowElement extends HTMLElement {
    get cells() { return nodeList(kidsNamed(this, "td", "th")); }
    get sectionRowIndex() { const p = this.parentNode; return p ? kidsNamed(p, "tr").indexOf(this) : -1; }
    get rowIndex() { const t = this.parentNode && (this.parentNode.localName === "table" ? this.parentNode : this.parentNode.parentNode); return t && t.localName === "table" ? [...t.rows].indexOf(this) : -1; }
    insertCell(i) { return insertAt(this, kidsNamed(this, "td", "th"), i, newEl("td"), "insertCell"); }
    deleteCell(i) { deleteAt(kidsNamed(this, "td", "th"), i, "deleteCell"); }
  }
  class HTMLTableCellElement extends HTMLElement { get cellIndex() { const p = this.parentNode; return p && p.localName === "tr" ? kidsNamed(p, "td", "th").indexOf(this) : -1; } }
  class HTMLHeadingElement extends HTMLElement {}
  class HTMLPreElement extends HTMLElement {}
  class HTMLBRElement extends HTMLElement {}
  class HTMLHRElement extends HTMLElement {}
  class HTMLUnknownElement extends HTMLElement {}
  function assignedSlotOf(n) {
    if (!shadowUsed()) return null;
    const s = wrap(H.assignedSlot(n.__rc_id));
    return s && s.getRootNode().mode === "open" ? s : null;
  }
  class HTMLSlotElement extends HTMLElement {
    get name() { return this.getAttribute("name") || ""; }
    set name(v) { this.setAttribute("name", String(v)); }
    assignedNodes(o) {
      const a = list(H.assignedNodes(this.__rc_id));
      if (!(o && o.flatten)) return a;
      const src = a.length ? a : Array.from(this.childNodes);
      const out = new NodeList();
      for (const n of src) {
        if (n instanceof HTMLSlotElement) out.push(...n.assignedNodes(o));
        else out.push(n);
      }
      return out;
    }
    assignedElements(o) { const l = new NodeList(); for (const n of this.assignedNodes(o)) if (n.nodeType === 1) l.push(n); return l; }
    assign() {}
  }
  class HTMLTimeElement extends HTMLElement { get dateTime() { return this.getAttribute("datetime") || ""; } set dateTime(v) { this.setAttribute("datetime", v); } }
  class HTMLVideoElement extends HTMLMediaElement { get playsInline() { return this.hasAttribute("playsinline"); } set playsInline(v) { this.toggleAttribute("playsinline", !!v); } }
  lazyMembers(HTMLVideoElement, ["videoWidth", "videoHeight", "poster", "disablePictureInPicture"],
    ["getVideoPlaybackQuality", "requestVideoFrameCallback", "cancelVideoFrameCallback", "requestPictureInPicture"]);
  class HTMLAudioElement extends HTMLMediaElement {}
  class HTMLPictureElement extends HTMLElement {}
  class HTMLSourceElement extends HTMLElement {}
  class HTMLObjectElement extends HTMLElement {}
  class HTMLEmbedElement extends HTMLElement {}
  class HTMLTitleElement extends HTMLElement { get text() { return this.textContent; } set text(v) { this.textContent = v; } }

  const SVG_ELEMENT_CLASSES = { svg: SVGElement };
  const ELEMENT_CLASSES = {
    a: HTMLAnchorElement, area: HTMLAnchorElement, img: HTMLImageElement, script: HTMLScriptElement, link: HTMLLinkElement,
    style: HTMLStyleElement, template: HTMLTemplateElement, input: HTMLInputElement, textarea: HTMLTextAreaElement,
    button: HTMLButtonElement, select: HTMLSelectElement, option: HTMLOptionElement, form: HTMLFormElement,
    iframe: HTMLIFrameElement, canvas: HTMLCanvasElement, video: HTMLVideoElement, audio: HTMLAudioElement,
    dialog: HTMLDialogElement, details: HTMLDetailsElement, body: HTMLBodyElement, head: HTMLHeadElement,
    html: HTMLHtmlElement, div: HTMLDivElement, span: HTMLSpanElement, p: HTMLParagraphElement, meta: HTMLMetaElement,
    label: HTMLLabelElement, ul: HTMLUListElement, ol: HTMLOListElement, li: HTMLLIElement, table: HTMLTableElement,
    tbody: HTMLTableSectionElement, thead: HTMLTableSectionElement, tfoot: HTMLTableSectionElement, tr: HTMLTableRowElement, td: HTMLTableCellElement, th: HTMLTableCellElement, h1: HTMLHeadingElement,
    h2: HTMLHeadingElement, h3: HTMLHeadingElement, h4: HTMLHeadingElement, h5: HTMLHeadingElement, h6: HTMLHeadingElement,
    pre: HTMLPreElement, br: HTMLBRElement, hr: HTMLHRElement, slot: HTMLSlotElement, time: HTMLTimeElement,
    picture: HTMLPictureElement, source: HTMLSourceElement, object: HTMLObjectElement, embed: HTMLEmbedElement,
    title: HTMLTitleElement,
  };

  // Script/style elements inserted by scripts take effect.
  function afterInsert(node, children) {
    if (!node || !node.isConnected) return;
    if (CE.size) { if (children) { for (const c of node.childNodes) ceConnected(c, true); } else ceConnected(node, true); }
    const check = n => {
      if (n.nodeType !== 1) return;
      const name = n.localName;
      if (name === "script") H.scriptInserted(n.__rc_id);
      else if (name === "style") H.stylesChanged();
      else if (name === "link" && /stylesheet/i.test(n.getAttribute("rel") || "")) { H.stylesChanged(); linkCheck(n); }
    };
    if (!children) check(node);
    if (node.nodeType === 1 || node.nodeType === 11) for (const id of H.descendantElements(node.__rc_id)) check(wrap(id));
  }
  function attrHook(el, name) {
    const tag = el.localName;
    if (tag === "link" && (name === "href" || name === "rel" || name === "media")) { H.stylesChanged(); if (el.isConnected && /stylesheet/i.test(el.getAttribute("rel") || "")) linkCheck(el); }
    else if (tag === "script" && name === "src") H.scriptInserted(el.__rc_id);
    else if (tag === "img" && (name === "src" || name === "srcset")) imgCheckCached(el);
  }

  // ---------------------------------------------------------------------
  // Mutation observers
  // ---------------------------------------------------------------------
  const IO_ACTIVE = new Set();
  let ioPending = false;
  function ioSchedule(delay) {
    if (ioPending || !IO_ACTIVE.size) return;
    ioPending = true;
    setTimeout(() => {
      ioPending = false;
      for (const o of [...IO_ACTIVE]) o.__rc_check();
    }, delay === undefined ? 100 : delay);
  }
  const OBSERVERS = [];
  let mutationScheduled = false;
  function queueMutation(type, target, extra) {
    if (IO_ACTIVE.size) ioSchedule();
    if (!OBSERVERS.length) return;
    for (const o of OBSERVERS) {
      for (const [node, opts] of o.__rc_targets) {
        const within = node === target || (opts.subtree && node.contains && node.contains(target));
        if (!within) continue;
        if (type === "childList" && !opts.childList) continue;
        if (type === "attributes" && !(opts.attributes || opts.attributeFilter || opts.attributeOldValue)) continue;
        if (type === "attributes" && opts.attributeFilter && !opts.attributeFilter.includes(extra.attributeName)) continue;
        if (type === "characterData" && !opts.characterData) continue;
        o.__rc_records.push({
          type, target,
          addedNodes: extra && extra.added ? [extra.added] : [], removedNodes: extra && extra.removed ? [extra.removed] : [],
          attributeName: extra ? extra.attributeName || null : null, oldValue: extra ? extra.oldValue || null : null,
          previousSibling: null, nextSibling: null,
        });
        break;
      }
    }
    if (!mutationScheduled) {
      mutationScheduled = true;
      queueMicrotask(() => {
        mutationScheduled = false;
        for (const o of OBSERVERS.slice()) {
          const r = o.takeRecords();
          if (r.length) try { o.__rc_cb(r, o); } catch (e) { reportError(e); }
        }
      });
    }
  }
  class MutationObserver {
    constructor(cb) { this.__rc_cb = cb; this.__rc_targets = []; this.__rc_records = []; }
    observe(node, opts) { opts = opts || {}; this.__rc_targets.push([node, opts]); if (!OBSERVERS.includes(this)) OBSERVERS.push(this); }
    disconnect() { this.__rc_targets = []; const i = OBSERVERS.indexOf(this); if (i >= 0) OBSERVERS.splice(i, 1); }
    takeRecords() { const r = this.__rc_records; this.__rc_records = []; return r; }
  }

  // Layout observers report everything as visible/sized once.
  // IntersectionObserver: real intersections against the viewport (or a
  // root element), rechecked after scrolling, resizing and DOM changes.
  // Reporting everything as visible made infinite-scroll pages (YouTube
  // comments) load forever.
  function ioMargins(str) {
    const parts = String(str || "0px").trim().split(/\s+/).map(p => {
      const m = /^(-?[\d.]+)(px|%)?$/.exec(p);
      if (!m || (m[2] === undefined && parseFloat(m[1]) !== 0)) throw new DOMException("rootMargin must be specified in pixels or percent", "SyntaxError");
      return { v: parseFloat(m[1]), pct: m[2] === "%" };
    });
    if (parts.length > 4) throw new DOMException("rootMargin must be specified in pixels or percent", "SyntaxError");
    const [t, r = t, b = t, l = r] = parts; // CSS margin shorthand
    return [t, r, b, l];
  }
  class IntersectionObserverEntry {
    constructor(init) { Object.assign(this, init); }
  }
  class IntersectionObserver {
    constructor(cb, opts) {
      if (typeof cb !== "function") throw new TypeError("IntersectionObserver: callback must be a function");
      opts = opts || {};
      this.__rc_cb = cb;
      this.__rc_els = new Map(); // element -> [thresholdIndex, isIntersecting]
      this.root = opts.root || null;
      this.rootMargin = opts.rootMargin === undefined ? "0px 0px 0px 0px" : String(opts.rootMargin);
      this.__rc_margin = ioMargins(this.rootMargin);
      let th = opts.threshold === undefined ? [0] : Array.isArray(opts.threshold) ? opts.threshold.map(Number) : [Number(opts.threshold)];
      if (th.some(t => !(t >= 0 && t <= 1))) throw new RangeError("Threshold values must be numbers between 0 and 1");
      this.thresholds = Object.freeze(th.sort((a, b) => a - b));
      this.__rc_queue = [];
    }
    observe(el) {
      if (!(el instanceof Element)) throw new TypeError("IntersectionObserver.observe: argument must be an Element");
      if (this.__rc_els.has(el)) return;
      this.__rc_els.set(el, [-1, false]);
      IO_ACTIVE.add(this);
      ioSchedule(0);
    }
    unobserve(el) {
      this.__rc_els.delete(el);
      if (!this.__rc_els.size) IO_ACTIVE.delete(this);
    }
    disconnect() { this.__rc_els.clear(); IO_ACTIVE.delete(this); }
    takeRecords() { const q = this.__rc_queue; this.__rc_queue = []; return q; }
    __rc_rootBounds() {
      let L, T, R, B;
      if (this.root && this.root.getBoundingClientRect) {
        const r = this.root.getBoundingClientRect();
        L = r.left; T = r.top; R = r.right; B = r.bottom;
      } else {
        L = 0; T = 0; R = G.innerWidth; B = G.innerHeight;
      }
      const w = R - L, h = B - T, m = this.__rc_margin;
      const px = (x, base) => x.pct ? x.v * base / 100 : x.v;
      return new DOMRect(L - px(m[3], w), T - px(m[0], h), w + px(m[1], w) + px(m[3], w), h + px(m[0], h) + px(m[2], h));
    }
    __rc_check() {
      if (!this.__rc_els.size) return;
      const rb = this.__rc_rootBounds();
      const now = H.now();
      for (const [el, prev] of this.__rc_els) {
        let r = el.getBoundingClientRect();
        // Not rendered (disconnected or display:none): never intersecting.
        const rendered = el.isConnected && (r.width > 0 || r.height > 0 || H.rect(el.__rc_id).some(v => v !== 0));
        let isect = false, ratio = 0, ir = new DOMRect(0, 0, 0, 0);
        if (rendered) {
          const x1 = Math.max(r.left, rb.left), y1 = Math.max(r.top, rb.top);
          const x2 = Math.min(r.right, rb.right), y2 = Math.min(r.bottom, rb.bottom);
          if (x2 >= x1 && y2 >= y1) {
            isect = true;
            ir = new DOMRect(x1, y1, x2 - x1, y2 - y1);
            const area = r.width * r.height;
            ratio = area > 0 ? (ir.width * ir.height) / area : 1;
          }
        }
        let idx = 0;
        while (idx < this.thresholds.length && this.thresholds[idx] <= ratio) idx++;
        if (!isect) idx = 0;
        if (idx !== prev[0] || isect !== prev[1]) {
          prev[0] = idx; prev[1] = isect;
          this.__rc_queue.push(new IntersectionObserverEntry({
            target: el, time: now, rootBounds: rb,
            boundingClientRect: r, intersectionRect: ir, isIntersecting: isect, intersectionRatio: ratio,
          }));
        }
      }
      if (this.__rc_queue.length) {
        const q = this.takeRecords();
        try { this.__rc_cb.call(this, q, this); } catch (e) { reportError(e); }
      }
    }
  }
  class ResizeObserver {
    constructor(cb) { this.__rc_cb = cb; this.__rc_els = new Set(); }
    observe(el) {
      this.__rc_els.add(el);
      setTimeout(() => {
        if (!this.__rc_els.has(el)) return;
        const r = el.getBoundingClientRect();
        const size = [{ inlineSize: r.width, blockSize: r.height }];
        try { this.__rc_cb([{ target: el, contentRect: r, borderBoxSize: size, contentBoxSize: size }], this); } catch (e) { reportError(e); }
      }, 0);
    }
    unobserve(el) { this.__rc_els.delete(el); }
    disconnect() { this.__rc_els.clear(); }
  }
  const PERF_OBSERVERS = new Set(), PERF_OBSERVED = ["mark", "measure", "navigation"];
  class PerformanceObserverEntryList {
    constructor() { throw new TypeError("Illegal constructor."); }
    getEntries() { return this.__rc_e.slice(); }
    getEntriesByType(t) { return this.__rc_e.filter(e => e.entryType === String(t)); }
    getEntriesByName(n, t) { return this.__rc_e.filter(e => e.name === String(n) && (t === undefined || e.entryType === String(t))); }
  }
  class PerformanceObserver {
    constructor(cb) { if (typeof cb !== "function") throw new TypeError("PerformanceObserver constructor: Argument 1 is not callable."); hidden(this, "__rc_cb", cb); hidden(this, "__rc_t", new Set()); hidden(this, "__rc_q", []); }
    static get supportedEntryTypes() { return Object.freeze(PERF_OBSERVED.slice()); }
    observe(o) {
      const many = o && o.entryTypes;
      if (!o || (many === undefined) === (o.type === undefined)) throw new TypeError("PerformanceObserver.observe: Either entryTypes or type must be present, not both");
      if (many) { this.__rc_t.clear(); for (const t of many) this.__rc_t.add(String(t)); }
      else { this.__rc_t.add(String(o.type)); if (o.buffered) for (const e of perfFind(undefined, String(o.type))) if (PERF_OBSERVED.includes(e.entryType)) perfQueue(this, e); }
      PERF_OBSERVERS.add(this);
    }
    disconnect() { PERF_OBSERVERS.delete(this); this.__rc_t.clear(); this.__rc_q.length = 0; }
    takeRecords() { return this.__rc_q.splice(0); }
  }
  function perfQueue(ob, e) {
    if (ob.__rc_q.push(e) > 1) return;
    setTimeout(() => {
      if (!ob.__rc_q.length) return;
      const l = Object.create(PerformanceObserverEntryList.prototype); hidden(l, "__rc_e", ob.takeRecords().sort((a, b) => a.startTime - b.startTime));
      try { ob.__rc_cb.call(ob, l, ob, { droppedEntriesCount: 0 }); } catch (x) { reportError(x); }
    }, 0);
  }
  const perfNew = e => { for (const ob of PERF_OBSERVERS) if (ob.__rc_t.has(e.entryType)) perfQueue(ob, e); };

  class DOMRect {
    constructor(x, y, w, h) { this.x = x || 0; this.y = y || 0; this.width = w || 0; this.height = h || 0; }
    get left() { return Math.min(this.x, this.x + this.width); } get right() { return Math.max(this.x, this.x + this.width); }
    get top() { return Math.min(this.y, this.y + this.height); } get bottom() { return Math.max(this.y, this.y + this.height); }
    toJSON() { return { x: this.x, y: this.y, width: this.width, height: this.height, top: this.top, left: this.left, right: this.right, bottom: this.bottom }; }
    static fromRect(r) { r = r || {}; return new DOMRect(r.x, r.y, r.width, r.height); }
  }
  const DOMEXCEPTION_CODES = { INDEX_SIZE_ERR: 1, DOMSTRING_SIZE_ERR: 2, HIERARCHY_REQUEST_ERR: 3, WRONG_DOCUMENT_ERR: 4,
    INVALID_CHARACTER_ERR: 5, NO_DATA_ALLOWED_ERR: 6, NO_MODIFICATION_ALLOWED_ERR: 7, NOT_FOUND_ERR: 8, NOT_SUPPORTED_ERR: 9,
    INUSE_ATTRIBUTE_ERR: 10, INVALID_STATE_ERR: 11, SYNTAX_ERR: 12, INVALID_MODIFICATION_ERR: 13, NAMESPACE_ERR: 14,
    INVALID_ACCESS_ERR: 15, VALIDATION_ERR: 16, TYPE_MISMATCH_ERR: 17, SECURITY_ERR: 18, NETWORK_ERR: 19, ABORT_ERR: 20,
    URL_MISMATCH_ERR: 21, QUOTA_EXCEEDED_ERR: 22, TIMEOUT_ERR: 23, INVALID_NODE_TYPE_ERR: 24, DATA_CLONE_ERR: 25 };
  // Legacy `code` for each named exception (WebIDL §2.8.1).
  const DOMEXCEPTION_NAME_CODES = { IndexSizeError: 1, HierarchyRequestError: 3, WrongDocumentError: 4, InvalidCharacterError: 5,
    NoModificationAllowedError: 7, NotFoundError: 8, NotSupportedError: 9, InUseAttributeError: 10, InvalidStateError: 11,
    SyntaxError: 12, InvalidModificationError: 13, NamespaceError: 14, InvalidAccessError: 15, TypeMismatchError: 17,
    SecurityError: 18, NetworkError: 19, AbortError: 20, URLMismatchError: 21, QuotaExceededError: 22, TimeoutError: 23,
    InvalidNodeTypeError: 24, DataCloneError: 25 };
  function qsContext(node, method) {
    const t = node && node.nodeType;
    return (t === 9 ? "Document" : t === 11 ? "DocumentFragment" : "Element") + "." + method;
  }
  // Firefox's DOMException has no own properties: everything is a getter
  // on the prototype, the error's location included.
  const DOMEX = new WeakMap();
  const ERROR_STACK = Object.getOwnPropertyDescriptor(Error.prototype, "stack");
  class DOMException extends Error {
    constructor(message, name) {
      super();
      const d = {
        message: message === undefined ? "" : String(message),
        name: name === undefined ? "Error" : String(name),
        fileName: this.fileName || "", lineNumber: this.lineNumber || 0, columnNumber: this.columnNumber || 0,
      };
      d.code = DOMEXCEPTION_NAME_CODES[d.name] || 0;
      delete this.fileName; delete this.lineNumber; delete this.columnNumber;
      DOMEX.set(this, d);
    }
  }
  {
    const field = (k, dflt) => function () { const d = DOMEX.get(this); return d ? d[k] : dflt; };
    const getters = {
      name: field("name", ""), message: field("message", ""), code: field("code", 0),
      result: function () { const d = DOMEX.get(this); return d && d.code ? 0x80530000 + d.code : 0; },
      filename: field("fileName", ""), lineNumber: field("lineNumber", 0), columnNumber: field("columnNumber", 0),
      data: function () { return null; },
    };
    for (const k in getters) {
      Object.defineProperty(getters[k], "name", { value: "get " + k });
      Object.defineProperty(DOMException.prototype, k, { get: getters[k], enumerable: true, configurable: true });
    }
    if (ERROR_STACK && ERROR_STACK.get) {
      Object.defineProperty(DOMException.prototype, "stack", {
        get: function stack() { return ERROR_STACK.get.call(this); },
        set: function stack(v) { if (ERROR_STACK.set) ERROR_STACK.set.call(this, v); },
        enumerable: true, configurable: true,
      });
    }
    Object.defineProperty(DOMException, "length", { value: 0 });
  }

  // ---------------------------------------------------------------------
  // Document
  // ---------------------------------------------------------------------
  class Document extends Node {
    get documentElement() { return wrap(H.documentElement()); }
    get head() { const r = H.query(0, "head", true); return r && r.length ? wrap(r[0]) : null; }
    get body() { const r = H.query(0, "body", true); return r && r.length ? wrap(r[0]) : null; }
    get title() { const t = H.query(0, "title", true); return t && t.length ? H.text(t[0]).replace(/\s+/g, " ").trim() : ""; }
    set title(v) { let t = this.querySelector("title"); if (!t) { t = this.createElement("title"); if (this.head) this.head.appendChild(t); } t.textContent = v; H.titleChanged(); }
    get URL() { return G.location.href; }
    get documentURI() { return G.location.href; }
    get baseURI() { return H.baseUrl(); }
    get domain() { return G.location.hostname; }
    get referrer() { return H.referrer(); }
    get readyState() { return H.readyState(); }
    get compatMode() { return H.quirks() ? "BackCompat" : "CSS1Compat"; }
    get characterSet() { return "UTF-8"; } get charset() { return "UTF-8"; } get inputEncoding() { return "UTF-8"; }
    get contentType() { return "text/html"; }
    get defaultView() { return G; }
    get doctype() { return this.compatMode === "BackCompat" ? null : DOCTYPE || (DOCTYPE = newDoctype("html", "", "")); }
    get visibilityState() { return H.hidden() ? "hidden" : "visible"; }
    get hidden() { return H.hidden(); }
    hasFocus() { return !H.hidden(); }
    get activeElement() { return this.__rc_focus || this.body; }
    get cookie() { return H.cookie(); }
    set cookie(v) { H.setCookie(String(v)); }
    get forms() { return this.querySelectorAll("form"); }
    get images() { return this.querySelectorAll("img"); }
    get links() { return this.querySelectorAll("a[href],area[href]"); }
    get scripts() { return this.querySelectorAll("script"); }
    get styleSheets() { const l = []; for (const e of this.querySelectorAll("style")) l.push(e.sheet); return l; }
    get adoptedStyleSheets() { return ADOPTED; }
    set adoptedStyleSheets(v) { ADOPTED = Array.from(v || []); syncAdopted(); }
    get fonts() { return FONTS; }
    get currentScript() { return wrap(H.currentScript()); }
    get scrollingElement() { return this.documentElement; }
    get location() { return G.location; }
    set location(v) { G.location.href = v; }
    get fullscreenElement() { return FS_EL && FS_EL.isConnected ? FS_EL : null; }
    get webkitFullscreenElement() { return this.fullscreenElement; }
    get webkitCurrentFullScreenElement() { return this.fullscreenElement; }
    get fullscreen() { return !!this.fullscreenElement; }
    get webkitIsFullScreen() { return !!this.fullscreenElement; }
    get fullscreenEnabled() { return true; }
    get webkitFullscreenEnabled() { return true; }
    webkitExitFullscreen() { return this.exitFullscreen(); }
    webkitCancelFullScreen() { return this.exitFullscreen(); }
    get pointerLockElement() { return null; }
    get implementation() { return IMPLEMENTATION; }
    getElementById(id) { const r = H.byId(String(id)); return r < 0 ? null : wrap(r); }
    getElementsByName(n) { return list(H.query(0, "[name=\"" + String(n).replace(/"/g, '\\"') + "\"]", false) || []); }
    createElement(t, opts) {
      const name = String(t).toLowerCase();
      const def = CE.get(opts && opts.is ? opts.is : name);
      if (def && CE_BY_CTOR.get(def.C) === name) return new def.C();
      return wrap(H.createElement(name, false));
    }
    createElementNS(ns, t) { const svg = ns === "http://www.w3.org/2000/svg"; return wrap(H.createElement(svg ? String(t) : String(t).toLowerCase(), svg)); }
    createTextNode(s) { return wrap(H.createText(String(s))); }
    createComment(s) { return wrap(H.createComment(String(s))); }
    createDocumentFragment() { return wrap(H.createFragment()); }
    createEvent(t) {
      if (arguments.length < 1) throw new TypeError("Document.createEvent: At least 1 argument required, but only 0 passed");
      const n = CREATE_EVENT[String(t).toLowerCase()];
      if (!n) throw new DOMException("Operation is not supported", "NotSupportedError");
      const e = makeEvent(n);
      e.__rc_trusted = false;
      if (evIs(e, "UIEvent")) e.__rc_d.view = G;
      return e;
    }
    createRange() { return new Range(); }
    createTreeWalker(root, show, filter) { return new TreeWalker(WALK_KEY, root, show, filter); }
    createNodeIterator(root, show, filter) { return new NodeIterator(WALK_KEY, root, show, filter); }
    importNode(n, deep) { return n && (n.nodeType === 1 || n.nodeType === 11) ? importInto(n, deep) : n.cloneNode(deep); }
    adoptNode(n) { return n; }
    elementFromPoint(x, y) { return wrap(H.elementAt(x, y)); }
    elementsFromPoint(x, y) { const e = this.elementFromPoint(x, y); return e ? [e] : []; }
    getSelection() { return G.getSelection(); }
    execCommand() { return false; }
    queryCommandSupported() { return false; }
    open() { return this; } close() {}
    write(...s) { H.documentWrite(s.join("")); }
    writeln(...s) { this.write(s.join("") + "\n"); }
    exitFullscreen() {
      if (!FS_EL) return Promise.reject(new TypeError("Not in fullscreen"));
      return new Promise(res => { leaveFullscreen(); setTimeout(res, 0); });
    }
    startViewTransition(cb) { const p = Promise.resolve().then(() => cb && cb()); return { finished: p, ready: p, updateCallbackDone: p, skipTransition() {} }; }
  }
  mixin(Document, parentMixin);
  // Traversal (DOM §6). A walker's currentNode may be moved anywhere, also
  // outside its root (lit walks template fragments with one such walker).
  const WALK_KEY = {};
  const walkInit = (w, key, root, show, filter) => {
    if (key !== WALK_KEY) throw new TypeError("Illegal constructor.");
    if (!root || typeof root.nodeType !== "number") throw new TypeError("Argument 1 is not an object.");
    w.__rc_root = root;
    w.__rc_show = show === undefined || show === null ? 0xFFFFFFFF : show >>> 0;
    w.__rc_filter = filter === undefined ? null : filter;
    w.__rc_busy = false;
  };
  const walkFilter = (w, n) => {
    if (w.__rc_busy) throw new DOMException("The filter is already running", "InvalidStateError");
    if (!((w.__rc_show >>> (n.nodeType - 1)) & 1)) return 3;
    const f = w.__rc_filter;
    if (!f) return 1;
    w.__rc_busy = true;
    try { return Number(typeof f === "function" ? f(n) : f.acceptNode(n)); } finally { w.__rc_busy = false; }
  };
  class TreeWalker {
    constructor(key, root, show, filter) { walkInit(this, key, root, show, filter); this.__rc_cur = root; }
    get root() { return this.__rc_root; }
    get whatToShow() { return this.__rc_show; }
    get filter() { return this.__rc_filter; }
    get currentNode() { return this.__rc_cur; }
    set currentNode(n) { if (!n || typeof n.nodeType !== "number") throw new TypeError("Value being assigned is not a Node"); this.__rc_cur = n; }
    parentNode() {
      let n = this.__rc_cur;
      while (n && n !== this.__rc_root) {
        n = n.parentNode;
        if (n && walkFilter(this, n) === 1) return this.__rc_cur = n;
      }
      return null;
    }
    __rc_children(first) {
      let n = first ? this.__rc_cur.firstChild : this.__rc_cur.lastChild;
      while (n) {
        const r = walkFilter(this, n);
        if (r === 1) return this.__rc_cur = n;
        if (r === 3) { const c = first ? n.firstChild : n.lastChild; if (c) { n = c; continue; } }
        while (n) {
          const s = first ? n.nextSibling : n.previousSibling;
          if (s) { n = s; break; }
          const p = n.parentNode;
          if (!p || p === this.__rc_root || p === this.__rc_cur) return null;
          n = p;
        }
      }
      return null;
    }
    firstChild() { return this.__rc_children(true); }
    lastChild() { return this.__rc_children(false); }
    __rc_siblings(next) {
      let n = this.__rc_cur;
      if (n === this.__rc_root) return null;
      for (;;) {
        let s = next ? n.nextSibling : n.previousSibling;
        while (s) {
          n = s;
          const r = walkFilter(this, n);
          if (r === 1) return this.__rc_cur = n;
          s = next ? n.firstChild : n.lastChild;
          if (r === 2 || !s) s = next ? n.nextSibling : n.previousSibling;
        }
        n = n.parentNode;
        if (!n || n === this.__rc_root || walkFilter(this, n) === 1) return null;
      }
    }
    nextSibling() { return this.__rc_siblings(true); }
    previousSibling() { return this.__rc_siblings(false); }
    previousNode() {
      let n = this.__rc_cur;
      while (n !== this.__rc_root) {
        let s = n.previousSibling;
        while (s) {
          n = s;
          let r = walkFilter(this, n), c;
          while (r !== 2 && (c = n.lastChild)) { n = c; r = walkFilter(this, n); }
          if (r === 1) return this.__rc_cur = n;
          s = n.previousSibling;
        }
        const p = n.parentNode;
        if (n === this.__rc_root || !p) return null;
        n = p;
        if (walkFilter(this, n) === 1) return this.__rc_cur = n;
      }
      return null;
    }
    nextNode() {
      let n = this.__rc_cur, r = 1;
      for (;;) {
        let c;
        while (r !== 2 && (c = n.firstChild)) {
          n = c;
          r = walkFilter(this, n);
          if (r === 1) return this.__rc_cur = n;
        }
        let s = null, t = n;
        while (t) {
          if (t === this.__rc_root) return null;
          s = t.nextSibling;
          if (s) { n = s; break; }
          t = t.parentNode;
        }
        if (!t) return null;
        r = walkFilter(this, n);
        if (r === 1) return this.__rc_cur = n;
      }
    }
  }
  class NodeIterator {
    constructor(key, root, show, filter) { walkInit(this, key, root, show, filter); this.__rc_ref = root; this.__rc_before = true; }
    get root() { return this.__rc_root; }
    get whatToShow() { return this.__rc_show; }
    get filter() { return this.__rc_filter; }
    get referenceNode() { return this.__rc_ref; }
    get pointerBeforeReferenceNode() { return this.__rc_before; }
    __rc_step(n, fwd) {
      const root = this.__rc_root;
      if (fwd) {
        if (n.firstChild) return n.firstChild;
        while (n && n !== root) { if (n.nextSibling) return n.nextSibling; n = n.parentNode; }
        return null;
      }
      if (n === root) return null;
      let s = n.previousSibling;
      if (!s) return n.parentNode;
      while (s.lastChild) s = s.lastChild;
      return s;
    }
    __rc_go(fwd) {
      let n = this.__rc_ref, before = this.__rc_before;
      for (;;) {
        if (before === fwd) before = !fwd;
        else { n = this.__rc_step(n, fwd); if (!n) return null; }
        if (walkFilter(this, n) === 1) { this.__rc_ref = n; this.__rc_before = before; return n; }
      }
    }
    nextNode() { return this.__rc_go(true); }
    previousNode() { return this.__rc_go(false); }
    detach() {}
  }
  // Custom states of elements (`:state(x)`), set through ElementInternals.
  class CustomStateSet extends Set {
    constructor(id) { super(); this.__rc_id = id; }
    __rc_sync() { H.setStates(this.__rc_id, [...this]); }
    add(v) { v = String(v); if (!this.has(v)) { super.add(v); this.__rc_sync(); } return this; }
    delete(v) { const r = super.delete(String(v)); if (r) this.__rc_sync(); return r; }
    clear() { if (this.size) { super.clear(); this.__rc_sync(); } }
  }
  // Documents that are not the page: jQuery and friends parse HTML into
  // them, so they must never alias the real document. Their nodes live in
  // the page's arena but are never attached to it, and scripts in them
  // never run.
  class InertDocument extends Node {
    get nodeType() { return 9; }
    get nodeName() { return "#document"; }
    get documentElement() { return this.firstElementChild; }
    get head() { const h = this.documentElement; return h ? h.querySelector("head") : null; }
    get body() { const h = this.documentElement; return h ? h.querySelector("body") : null; }
    get title() { const t = this.querySelector("title"); return t ? t.textContent : ""; }
    get readyState() { return "complete"; }
    get defaultView() { return null; }
    get location() { return null; }
    get URL() { return "about:blank"; }
    get baseURI() { return DOC.baseURI; }
    get ownerDocument() { return null; }
    get implementation() { return IMPLEMENTATION; }
    get cookie() { return ""; } set cookie(v) {}
    getElementById(id) { const r = H.query(this.__rc_id, "#" + CSS.escape(String(id)), true); return r && r.length ? wrap(r[0]) : null; }
    createElement(t) { return DOC.createElement(t); }
    createElementNS(ns, t) { return DOC.createElementNS(ns, t); }
    createTextNode(s) { return DOC.createTextNode(s); }
    createComment(s) { return DOC.createComment(s); }
    createDocumentFragment() { return DOC.createDocumentFragment(); }
    createEvent(t) { return DOC.createEvent(t); }
    createRange() { return DOC.createRange(); }
    createTreeWalker(root, show, filter) { return new TreeWalker(WALK_KEY, root, show, filter); }
    createNodeIterator(root, show, filter) { return new NodeIterator(WALK_KEY, root, show, filter); }
    importNode(n, deep) { return n && (n.nodeType === 1 || n.nodeType === 11) ? importInto(n, deep) : n.cloneNode(deep); }
    adoptNode(n) { return n; }
  }
  mixin(InertDocument, parentMixin);
  function inertDocument(html) {
    const id = H.parseDocument(String(html));
    if (id < 0) throw new DOMException("out of memory", "QuotaExceededError");
    const d = Object.create(InertDocument.prototype);
    d.__rc_id = id;
    WRAP.set(id, d);
    return d;
  }
  const esc = s => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;");
  const IMPLEMENTATION = {
    createHTMLDocument(title) { return inertDocument("<!DOCTYPE html><html><head>" + (title === undefined ? "" : "<title>" + esc(title) + "</title>") + "</head><body></body></html>"); },
    createDocument() { return inertDocument("<html><head></head><body></body></html>"); },
    createDocumentType(name, p, s) { return newDoctype(String(name), String(p === undefined ? "" : p), String(s === undefined ? "" : s)); },
    hasFeature() { return true; },
  };
  // XML documents from DOMParser ("text/xml", "application/xml"): a small
  // DOM kept in script, with names in their original case, for data such
  // as DASH manifests, RSS and API responses. It is never rendered.
  class XmlNode {
    constructor(type, doc) { this.nodeType = type; this.ownerDocument = doc; this.parentNode = null; this.childNodes = xmlList([]); }
    get parentElement() { const p = this.parentNode; return p && p.nodeType === 1 ? p : null; }
    get firstChild() { return this.childNodes[0] || null; }
    get lastChild() { return this.childNodes[this.childNodes.length - 1] || null; }
    get nextSibling() { const p = this.parentNode; if (!p) return null; const l = p.childNodes; return l[l.indexOf(this) + 1] || null; }
    get previousSibling() { const p = this.parentNode; if (!p) return null; const l = p.childNodes; const i = l.indexOf(this); return i > 0 ? l[i - 1] : null; }
    get nodeValue() { return this.nodeType === 3 || this.nodeType === 4 || this.nodeType === 8 || this.nodeType === 7 ? this.data : null; }
    set nodeValue(v) { if (this.data !== undefined) this.data = String(v); }
    get textContent() {
      if (this.nodeType === 9) return null;
      if (this.data !== undefined) return this.data;
      let out = "";
      const walk = n => { for (const c of n.childNodes) { if (c.nodeType === 3 || c.nodeType === 4) out += c.data; else if (c.nodeType === 1) walk(c); } };
      walk(this);
      return out;
    }
    set textContent(v) {
      if (this.data !== undefined) { this.data = String(v); return; }
      for (const c of this.childNodes) c.parentNode = null;
      this.childNodes.length = 0;
      if (String(v) !== "") this.appendChild(this.ownerDocument.createTextNode(String(v)));
    }
    get baseURI() { return DOC.baseURI; }
    get isConnected() { return false; }
    hasChildNodes() { return this.childNodes.length > 0; }
    getRootNode() { let n = this; while (n.parentNode) n = n.parentNode; return n; }
    contains(o) { for (let n = o; n; n = n.parentNode) if (n === this) return true; return false; }
    isSameNode(o) { return o === this; }
    appendChild(c) { return this.insertBefore(c, null); }
    insertBefore(c, ref) {
      if (!(c instanceof XmlNode)) throw new DOMException("Node cannot be inserted into an XML document here", "HierarchyRequestError");
      if (c.nodeType === 11) { for (const k of [...c.childNodes]) this.insertBefore(k, ref); return c; }
      if (c.parentNode) c.parentNode.removeChild(c);
      const l = this.childNodes, i = ref ? l.indexOf(ref) : -1;
      if (ref && i < 0) throw new DOMException("The reference node is not a child", "NotFoundError");
      if (i < 0) l.push(c); else l.splice(i, 0, c);
      c.parentNode = this;
      return c;
    }
    removeChild(c) {
      const l = this.childNodes, i = l.indexOf(c);
      if (i < 0) throw new DOMException("The node is not a child", "NotFoundError");
      l.splice(i, 1); c.parentNode = null;
      return c;
    }
    replaceChild(n, old) { this.insertBefore(n, old); return this.removeChild(old); }
    remove() { if (this.parentNode) this.parentNode.removeChild(this); }
    cloneNode(deep) {
      let c;
      if (this.nodeType === 1) { c = new XmlElement(this.ownerDocument, this.tagName); c.__rc_attrs = this.__rc_attrs.map(([k, v]) => [k, v]); }
      else if (this.nodeType === 9) c = new XmlDocument();
      else if (this.nodeType === 11) c = new XmlNode(11, this.ownerDocument);
      else { c = new XmlNode(this.nodeType, this.ownerDocument); c.data = this.data; if (this.target) c.target = this.target; }
      if (deep) for (const k of this.childNodes) c.appendChild(k.cloneNode(true));
      return c;
    }
    get nodeName() {
      switch (this.nodeType) {
        case 1: return this.tagName; case 3: return "#text"; case 4: return "#cdata-section"; case 7: return this.target;
        case 8: return "#comment"; case 9: return "#document"; case 11: return "#document-fragment"; default: return "";
      }
    }
    normalize() {}
    // Elements below a node, in document order.
    __rc_elements(out = []) { for (const c of this.childNodes) if (c.nodeType === 1) { out.push(c); c.__rc_elements(out); } return out; }
    getElementsByTagName(t) { t = String(t); return xmlList(this.__rc_elements().filter(e => t === "*" || e.tagName === t || e.localName === t)); }
    getElementsByTagNameNS(ns, t) { t = String(t); return xmlList(this.__rc_elements().filter(e => (t === "*" || e.localName === t) && (ns === "*" || ns == null || e.namespaceURI === ns))); }
    querySelectorAll(sel) { const m = xmlSelector(sel); return xmlList(this.__rc_elements().filter(e => m(e, this))); }
    querySelector(sel) { const m = xmlSelector(sel); return this.__rc_elements().find(e => m(e, this)) || null; }
    get children() { return xmlList(this.childNodes.filter(c => c.nodeType === 1)); }
    get childElementCount() { return this.children.length; }
    get firstElementChild() { return this.childNodes.find(c => c.nodeType === 1) || null; }
    get lastElementChild() { const l = this.children; return l[l.length - 1] || null; }
    addEventListener() {} removeEventListener() {} dispatchEvent() { return true; }
  }
  const xmlList = a => { a.item = i => a[i] || null; return a; };
  class XmlElement extends XmlNode {
    constructor(doc, name) { super(1, doc); this.tagName = name; this.__rc_attrs = []; }
    get localName() { const i = this.tagName.indexOf(":"); return i < 0 ? this.tagName : this.tagName.slice(i + 1); }
    get prefix() { const i = this.tagName.indexOf(":"); return i < 0 ? null : this.tagName.slice(0, i); }
    get namespaceURI() {
      const p = this.prefix, key = p ? "xmlns:" + p : "xmlns";
      for (let n = this; n && n.nodeType === 1; n = n.parentNode) { const v = n.getAttribute(key); if (v !== null) return v; }
      return null;
    }
    get id() { return this.getAttribute("id") || ""; }
    get attributes() { const m = new NamedNodeMap(); for (const [k, v] of this.__rc_attrs) m.push(new Attr(this, k, v)); return m; }
    getAttribute(n) { const a = this.__rc_attrs.find(a => a[0] === String(n)); return a ? a[1] : null; }
    getAttributeNS(ns, n) { n = String(n); const a = this.__rc_attrs.find(a => a[0] === n || a[0].endsWith(":" + n)); return a ? a[1] : null; }
    getAttributeNames() { return this.__rc_attrs.map(a => a[0]); }
    getAttributeNode(n) { const v = this.getAttribute(n); return v === null ? null : new Attr(this, String(n), v); }
    hasAttribute(n) { return this.getAttribute(n) !== null; }
    hasAttributeNS(ns, n) { return this.getAttributeNS(ns, n) !== null; }
    hasAttributes() { return this.__rc_attrs.length > 0; }
    setAttribute(n, v) { n = String(n); v = String(v); const a = this.__rc_attrs.find(a => a[0] === n); if (a) a[1] = v; else this.__rc_attrs.push([n, v]); }
    setAttributeNS(ns, n, v) { this.setAttribute(n, v); }
    removeAttribute(n) { this.__rc_attrs = this.__rc_attrs.filter(a => a[0] !== String(n)); }
    get innerHTML() { return this.childNodes.map(xmlSerialize).join(""); }
    get outerHTML() { return xmlSerialize(this); }
    get nextElementSibling() { let n = this.nextSibling; while (n && n.nodeType !== 1) n = n.nextSibling; return n; }
    get previousElementSibling() { let n = this.previousSibling; while (n && n.nodeType !== 1) n = n.previousSibling; return n; }
    matches(sel) { return xmlSelector(sel)(this, null); }
    closest(sel) { const m = xmlSelector(sel); for (let n = this; n && n.nodeType === 1; n = n.parentNode) if (m(n, null)) return n; return null; }
  }
  class XmlDocument extends XmlNode {
    constructor() { super(9, null); this.ownerDocument = null; }
    get documentElement() { return this.childNodes.find(c => c.nodeType === 1) || null; }
    get contentType() { return "application/xml"; }
    get characterSet() { return "UTF-8"; }
    get doctype() { return null; }
    createElement(n) { return new XmlElement(this, String(n)); }
    createElementNS(ns, n) { const e = new XmlElement(this, String(n)); if (ns) e.setAttribute(e.prefix ? "xmlns:" + e.prefix : "xmlns", ns); return e; }
    createTextNode(t) { const n = new XmlNode(3, this); n.data = String(t); return n; }
    createComment(t) { const n = new XmlNode(8, this); n.data = String(t); return n; }
    createCDATASection(t) { const n = new XmlNode(4, this); n.data = String(t); return n; }
    createProcessingInstruction(target, t) { const n = new XmlNode(7, this); n.target = String(target); n.data = String(t); return n; }
    createDocumentFragment() { return new XmlNode(11, this); }
    importNode(n, deep) { const c = n.cloneNode(deep); const own = x => { x.ownerDocument = this; x.childNodes.forEach(own); }; own(c); return c; }
    adoptNode(n) { n.remove(); const own = x => { x.ownerDocument = this; x.childNodes.forEach(own); }; own(n); return n; }
    getElementById(id) { return this.__rc_elements().find(e => e.getAttribute("id") === String(id)) || null; }
    evaluate() { throw new DOMException("XPath is not supported", "NotSupportedError"); }
  }
  // Selectors for XML documents: type, #id, .class, [attr], [attr=v] (and
  // ^= $= *= ~=), *, compounds, and descendant / child combinators.
  function xmlSelector(sel) {
    const groups = String(sel).split(",").map(g => g.trim()).filter(Boolean);
    const parseCompound = c => {
      const parts = [];
      const re = /([#.]?[\w:-]+|\*|\[\s*([\w:-]+)\s*(?:([~^$*|]?=)\s*(?:"([^"]*)"|'([^']*)'|([^\]\s]*)))?\s*\])/g;
      let m;
      while ((m = re.exec(c))) parts.push(m);
      return e => parts.every(m => {
        const t = m[1];
        if (t === "*") return true;
        if (t[0] === "#") return e.getAttribute("id") === t.slice(1);
        if (t[0] === ".") return (e.getAttribute("class") || "").split(/\s+/).includes(t.slice(1));
        if (t[0] === "[") {
          const v = e.getAttribute(m[2]);
          if (v === null) return false;
          if (!m[3]) return true;
          const w = m[4] ?? m[5] ?? m[6] ?? "";
          switch (m[3]) {
            case "=": return v === w; case "^=": return v.startsWith(w); case "$=": return v.endsWith(w);
            case "*=": return v.includes(w); case "~=": return v.split(/\s+/).includes(w); case "|=": return v === w || v.startsWith(w + "-");
          }
          return false;
        }
        return e.tagName === t || e.localName === t;
      });
    };
    const matchers = groups.map(g => {
      const toks = g.replace(/\s*>\s*/g, " > ").split(/\s+/);
      const steps = [];
      let comb = " ";
      for (const t of toks) { if (t === ">") { comb = ">"; continue; } steps.push([comb, parseCompound(t)]); comb = " "; }
      return (e, scope) => {
        const match = (el, i) => {
          if (!steps[i][1](el)) return false;
          if (i === 0) return true;
          const c = steps[i][0];
          for (let p = el.parentNode; p && p.nodeType === 1 && p !== scope; p = p.parentNode) {
            if (match(p, i - 1)) return true;
            if (c === ">") return false;
          }
          return false;
        };
        return match(e, steps.length - 1);
      };
    });
    return (e, scope) => matchers.some(m => m(e, scope));
  }
  const xmlEsc = (s, attr) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(attr ? /"/g : /$^/, "&quot;");
  function xmlSerialize(n) {
    switch (n.nodeType) {
      case 1: {
        const a = n.__rc_attrs.map(([k, v]) => " " + k + '="' + xmlEsc(v, true) + '"').join("");
        return n.childNodes.length ? "<" + n.tagName + a + ">" + n.childNodes.map(xmlSerialize).join("") + "</" + n.tagName + ">" : "<" + n.tagName + a + "/>";
      }
      case 3: return xmlEsc(n.data, false);
      case 4: return "<![CDATA[" + n.data + "]]>";
      case 7: return "<?" + n.target + " " + n.data + "?>";
      case 8: return "<!--" + n.data + "-->";
      case 9: case 11: return n.childNodes.map(xmlSerialize).join("");
    }
    return "";
  }
  const XML_ENTITIES = { lt: "<", gt: ">", amp: "&", quot: '"', apos: "'" };
  const xmlUnescape = s => s.indexOf("&") < 0 ? s : s.replace(/&(#x[0-9a-fA-F]+|#\d+|\w+);/g, (m, e) =>
    e[0] === "#" ? String.fromCodePoint(e[1] === "x" ? parseInt(e.slice(2), 16) : parseInt(e.slice(1), 10)) : (XML_ENTITIES[e] ?? m));
  function parseXml(src) {
    const doc = new XmlDocument();
    const fail = msg => {
      const d = new XmlDocument();
      const e = d.createElementNS("http://www.mozilla.org/newlayout/xml/parsererror.xml", "parsererror");
      e.appendChild(d.createTextNode("XML Parsing Error: " + msg));
      d.appendChild(e);
      return d;
    };
    src = String(src);
    let i = 0, cur = doc;
    const n = src.length;
    while (i < n) {
      const lt = src.indexOf("<", i);
      const end = lt < 0 ? n : lt;
      if (end > i) {
        const text = src.slice(i, end);
        if (cur !== doc) cur.appendChild(doc.createTextNode(xmlUnescape(text)));
        else if (text.trim()) return fail("junk after document element");
      }
      if (lt < 0) break;
      if (src.startsWith("<!--", lt)) {
        const e = src.indexOf("-->", lt + 4);
        if (e < 0) return fail("unclosed comment");
        cur.appendChild(doc.createComment(src.slice(lt + 4, e)));
        i = e + 3;
      } else if (src.startsWith("<![CDATA[", lt)) {
        const e = src.indexOf("]]>", lt + 9);
        if (e < 0) return fail("unclosed CDATA section");
        cur.appendChild(doc.createCDATASection(src.slice(lt + 9, e)));
        i = e + 3;
      } else if (src.startsWith("<?", lt)) {
        const e = src.indexOf("?>", lt + 2);
        if (e < 0) return fail("unclosed processing instruction");
        const body = src.slice(lt + 2, e), sp = body.search(/\s/);
        const target = sp < 0 ? body : body.slice(0, sp);
        if (target.toLowerCase() !== "xml") cur.appendChild(doc.createProcessingInstruction(target, sp < 0 ? "" : body.slice(sp + 1).trim()));
        i = e + 2;
      } else if (src.startsWith("<!", lt)) {
        // DOCTYPE (with an optional internal subset): skipped.
        let depth = 0, j = lt + 2;
        for (; j < n; j++) { const ch = src[j]; if (ch === "[") depth++; else if (ch === "]") depth--; else if (ch === ">" && depth <= 0) break; }
        i = j + 1;
      } else if (src[lt + 1] === "/") {
        const e = src.indexOf(">", lt);
        if (e < 0) return fail("unclosed end tag");
        const name = src.slice(lt + 2, e).trim();
        if (cur === doc || cur.tagName !== name) return fail("mismatched tag: expected </" + (cur.tagName || "") + ">, found </" + name + ">");
        cur = cur.parentNode;
        i = e + 1;
      } else {
        const m = /^<([^\s/>]+)/.exec(src.slice(lt, lt + 256));
        if (!m) return fail("not well-formed");
        const el = new XmlElement(doc, m[1]);
        let j = lt + m[0].length;
        const attrRe = /\s*([^\s=/>]+)\s*=\s*("([^"]*)"|'([^']*)')|\s*(\/?>)/y;
        let closed = false, selfClose = false;
        while (j < n) {
          attrRe.lastIndex = j;
          const a = attrRe.exec(src);
          if (!a) return fail("not well-formed (in <" + m[1] + ">)");
          j = attrRe.lastIndex;
          if (a[5]) { closed = true; selfClose = a[5] === "/>"; break; }
          el.__rc_attrs.push([a[1], xmlUnescape(a[3] ?? a[4] ?? "")]);
        }
        if (!closed) return fail("unclosed tag <" + m[1] + ">");
        if (cur === doc && doc.documentElement) return fail("junk after document element");
        cur.appendChild(el);
        if (!selfClose) cur = el;
        i = j;
      }
    }
    if (cur !== doc) return fail("no element found: <" + cur.tagName + "> not closed");
    if (!doc.documentElement) return fail("no root element found");
    return doc;
  }
  class DOMParser {
    parseFromString(str, type) {
      type = String(type === undefined ? "text/html" : type);
      if (type === "text/xml" || type === "application/xml") return parseXml(str);
      if (!["text/html", "image/svg+xml", "application/xhtml+xml"].includes(type)) throw new TypeError("DOMParser.parseFromString: '" + type + "' (value of argument 2) is not a valid value for enumeration SupportedType.");
      // HTML, and SVG/XHTML parsed as HTML (so they can be inserted into the page).
      return inertDocument(str);
    }
  }
  class XMLSerializer {
    serializeToString(n) {
      if (n instanceof XmlNode) return xmlSerialize(n);
      if (n && n.nodeType === 9) return n.documentElement ? n.documentElement.outerHTML : "";
      return n.outerHTML !== undefined ? n.outerHTML : n.textContent;
    }
  }

  const FONTS = { ready: Promise.resolve(), status: "loaded", add() {}, delete() {}, check() { return true; }, load() { return Promise.resolve([]); }, addEventListener() {}, forEach() {}, [Symbol.iterator]: function* () {} };

  const document = Object.create(Document.prototype);
  document.__rc_id = 0;
  document.__rc_focus = null;
  WRAP.set(0, document);

  // ---------------------------------------------------------------------
  // Timers & scheduling (driven by the content thread)
  // ---------------------------------------------------------------------
  const TIMERS = new Map();
  function setTimeout(fn, ms, ...args) { const id = H.timerSet(Math.max(0, +ms || 0), false); TIMERS.set(id, [fn, args]); return id; }
  function setInterval(fn, ms, ...args) { const id = H.timerSet(Math.max(4, +ms || 0), true); TIMERS.set(id, [fn, args]); return id; }
  function clearTimeout(id) { if (TIMERS.delete(id)) H.timerClear(id); }
  const RAF = new Map(); let rafId = 0;
  function requestAnimationFrame(cb) { rafId++; RAF.set(rafId, cb); H.rafRequest(); return rafId; }
  function cancelAnimationFrame(id) { RAF.delete(id); }
  // requestIdleCallback: the content thread calls __rcIdle(budget) when
  // nothing else is pending, as Firefox runs idle callbacks.
  const IDLE = new Map(); let idleId = 0;
  const IDLE_DEADLINE = new WeakMap();
  class IdleDeadline {
    constructor() { throw new TypeError("Illegal constructor."); }
    timeRemaining() {
      const s = IDLE_DEADLINE.get(this);
      if (!s) throw new TypeError("'timeRemaining' called on an object that does not implement interface IdleDeadline.");
      return s.didTimeout ? 0 : Math.max(0, s.end - G.performance.now());
    }
    get didTimeout() {
      const s = IDLE_DEADLINE.get(this);
      if (!s) throw new TypeError("'get didTimeout' called on an object that does not implement interface IdleDeadline.");
      return s.didTimeout;
    }
  }
  Object.defineProperty(IdleDeadline.prototype, "didTimeout", { enumerable: true });
  Object.defineProperty(IdleDeadline.prototype, "timeRemaining", { enumerable: true });
  function idleDeadline(end, didTimeout) {
    const d = Object.create(IdleDeadline.prototype);
    IDLE_DEADLINE.set(d, { end, didTimeout });
    return d;
  }
  function requestIdleCallback(cb, options) {
    if (typeof cb !== "function") throw new TypeError("Window.requestIdleCallback: Argument 1 is not callable.");
    const id = ++idleId;
    const entry = { cb, timer: 0 };
    const timeout = options && options.timeout > 0 ? +options.timeout : 0;
    if (timeout) {
      entry.timer = setTimeout(() => {
        if (IDLE.get(id) !== entry) return;
        IDLE.delete(id);
        try { cb(idleDeadline(0, true)); } catch (e) { reportError(e); }
      }, timeout);
    }
    IDLE.set(id, entry);
    H.idleRequest();
    return id;
  }
  function cancelIdleCallback(id) {
    const e = IDLE.get(id);
    if (!e) return;
    if (e.timer) clearTimeout(e.timer);
    IDLE.delete(id);
  }
  H.hookIdle = function (budget) {
    const end = G.performance.now() + budget;
    // Callbacks requested during this idle period wait for the next one.
    const queued = [...IDLE.keys()];
    let ran = 0;
    for (const id of queued) {
      const e = IDLE.get(id);
      if (!e) continue;
      if (ran && G.performance.now() >= end) break;
      IDLE.delete(id);
      if (e.timer) clearTimeout(e.timer);
      ran++;
      try { e.cb(idleDeadline(end, false)); } catch (err) { reportError(err); }
    }
    if (IDLE.size) H.idleRequest();
  };
  const queueMicrotask = cb => { Promise.resolve().then(cb).catch(reportError); };

  // Called from Rust.
  H.hookFireTimer = function (id, repeating) {
    const t = TIMERS.get(id);
    if (!t) return;
    if (!repeating) TIMERS.delete(id);
    const [fn, args] = t;
    try { if (typeof fn === "function") fn(...args); else if (!NO_EVAL || H.cspEval(String(fn))) (0, eval_)(String(fn)); } catch (e) { reportError(e); }
  };
  H.hookCsp = function (init) {
    const ev = new G.SecurityPolicyViolationEvent("securitypolicyviolation", { ...init, bubbles: true, composed: true });
    ev.__rc_trusted = true;
    (H.isWorker ? G : DOC).dispatchEvent(ev);
  };
  H.hookFrame = function () {
    const cbs = [...RAF.values()]; RAF.clear();
    const now = H.now();
    for (const cb of cbs) { try { cb(now); } catch (e) { reportError(e); } }
  };
  // element.animate(): the engine runs the animation, this is its handle.
  const ANIMATIONS = new Map();
  const TIMELINE = { get currentTime() { return H.now(); }, get duration() { return null; } };
  function keyframeCss(kf) {
    // An array of keyframes, or an object of value lists.
    let list = [];
    const special = ["offset", "easing", "composite", "computedOffset"];
    if (kf == null) return "";
    if (typeof kf[Symbol.iterator] === "function") list = Array.from(kf, f => Object.assign({}, f));
    else {
      const at = new Map();
      const put = (o, k, v) => { let f = at.get(o); if (!f) at.set(o, f = { offset: o }); f[k] = v; };
      const offs = kf.offset == null ? [] : [].concat(kf.offset);
      for (const k of Object.keys(kf)) {
        if (special.includes(k)) continue;
        const v = [].concat(kf[k]);
        v.forEach((x, i) => put(offs[i] != null ? offs[i] : v.length === 1 ? 1 : i / (v.length - 1), k, x));
      }
      list = [...at.values()].sort((a, b) => a.offset - b.offset);
      const es = kf.easing == null ? [] : [].concat(kf.easing);
      if (es.length) list.forEach((f, i) => { f.easing = es[i % es.length]; });
    }
    // Missing offsets: the ends, and evenly in between.
    const n = list.length;
    if (!n) return "";
    if (list[n - 1].offset == null) list[n - 1].offset = 1;
    if (list[0].offset == null) list[0].offset = 0;
    for (let i = 1; i < n; i++) {
      if (list[i].offset != null) continue;
      let j = i; while (list[j].offset == null) j++;
      const a = list[i - 1].offset, b = list[j].offset;
      for (let k = i; k < j; k++) list[k].offset = a + (b - a) * (k - i + 1) / (j - i + 1);
    }
    const name = k => k === "cssFloat" ? "float" : k === "cssOffset" ? "offset" : k.startsWith("--") ? k : camelToKebab(k);
    return list.map(f => {
      if (!(f.offset >= 0 && f.offset <= 1)) throw new TypeError("Element.animate: Offset must be between 0 and 1.");
      const d = Object.keys(f).filter(k => !special.includes(k)).map(k => name(k) + ":" + String(f[k]).replace(/[{};]/g, "") + ";").join("");
      return f.offset * 100 + "%{" + d + (f.easing ? "animation-timing-function:" + String(f.easing).replace(/[{};]/g, "") + ";" : "") + "}";
    }).join("");
  }
  class Animation extends EventTarget {
    constructor(effect, timeline) {
      super();
      const t = effect && effect.__rc_timing || {};
      Object.defineProperty(this, "__rc_a", { value: { id: 0, state: "idle", time: null }, enumerable: false });
      this.effect = effect || null; this.timeline = timeline === undefined ? TIMELINE : timeline; this.id = String(t.id || ""); this.playbackRate = 1; this.pending = false; this.replaceState = "active";
      this.onfinish = null; this.oncancel = null; this.onremove = null;
      this.ready = Promise.resolve(this);
      this.__rc_reset();
    }
    __rc_reset() {
      const a = this.__rc_a;
      this.finished = new Promise((res, rej) => { a.res = res; a.rej = rej; });
      this.finished.catch(() => {});
      a.settled = false;
    }
    __rc_start() {
      const e = this.effect, a = this.__rc_a;
      if (!e || !e.target) return;
      const t = e.__rc_timing;
      a.id = H.animStart(e.target.__rc_id, e.__rc_pseudo, e.__rc_css, [t.duration, t.delay, t.iterations], t.easing, t.direction, t.fill === "auto" ? "none" : t.fill);
      a.state = "running";
      ANIMATIONS.set(a.id, this);
    }
    get playState() { return this.__rc_a.state; }
    get startTime() { const c = this.currentTime; return c === null || this.__rc_a.state === "paused" ? null : H.now() - c; }
    set startTime(v) { if (v !== null) this.currentTime = H.now() - v; }
    get currentTime() {
      const a = this.__rc_a;
      if (a.state === "idle") return null;
      if (a.state === "finished") return a.time;
      const t = H.animTime(a.id);
      return t < 0 ? null : t;
    }
    set currentTime(v) {
      const a = this.__rc_a;
      if (v === null) return;
      if (a.state === "idle" || a.state === "finished") { const was = a.state; if (a.id) H.animControl(a.id, "cancel", 0); this.__rc_start(); if (was === "finished") this.__rc_reset(); }
      H.animControl(a.id, "seek", +v);
    }
    play() {
      const a = this.__rc_a;
      if (a.state === "running") return;
      if (a.state === "paused") { a.state = "running"; H.animControl(a.id, "play", 0); return; }
      if (a.state === "finished") { H.animControl(a.id, "cancel", 0); this.__rc_reset(); }
      this.__rc_start();
    }
    pause() { const a = this.__rc_a; if (a.state === "idle") this.__rc_start(); if (a.state === "running") { a.state = "paused"; H.animControl(a.id, "pause", 0); } }
    finish() {
      const a = this.__rc_a;
      if (a.state === "finished") return;
      if (this.effect && this.effect.getComputedTiming().endTime === Infinity) throw new DOMException("Can't finish an animation that never ends", "InvalidStateError");
      if (a.state === "idle") this.__rc_start();
      H.animControl(a.id, "finish", 0);
      this.__rc_done();
    }
    cancel() {
      const a = this.__rc_a;
      if (a.state === "idle") return;
      H.animControl(a.id, "cancel", 0); ANIMATIONS.delete(a.id);
      a.state = "idle";
      if (!a.settled) { a.settled = true; a.rej(new DOMException("The operation was aborted.", "AbortError")); this.__rc_reset(); }
      setTimeout(() => this.__rc_fire("cancel", null), 0);
    }
    reverse() {
      const e = this.effect; if (!e) return;
      const t = e.__rc_timing, at = this.currentTime, end = t.delay + t.duration * t.iterations;
      t.direction = { normal: "reverse", reverse: "normal", alternate: "alternate-reverse", "alternate-reverse": "alternate" }[t.direction];
      const a = this.__rc_a;
      if (a.id) { H.animControl(a.id, "cancel", 0); ANIMATIONS.delete(a.id); }
      if (a.settled) this.__rc_reset();
      this.__rc_start();
      if (at !== null && isFinite(end)) H.animControl(a.id, "seek", Math.max(0, end - at));
    }
    updatePlaybackRate(r) { this.playbackRate = +r; }
    persist() {}
    commitStyles() {
      const e = this.effect, cs = G.getComputedStyle(e.target);
      for (const k of e.__rc_props) e.target.style.setProperty(k, cs.getPropertyValue(k));
    }
    __rc_done() {
      const a = this.__rc_a;
      if (a.state === "finished" || a.settled) return;
      a.time = this.effect ? this.effect.getComputedTiming().endTime : 0;
      a.state = "finished";
      if (this.effect && !/^(forwards|both)$/.test(this.effect.__rc_timing.fill)) ANIMATIONS.delete(a.id);
      a.settled = true; a.res(this);
      queueMicrotask(() => this.__rc_fire("finish", a.time));
    }
    __rc_fire(type, currentTime) {
      const ev = new G.AnimationPlaybackEvent(type, { currentTime, timelineTime: H.now() });
      ev.__rc_trusted = true;
      this.dispatchEvent(ev);
    }
  }
  class AnimationEffect {}
  class KeyframeEffect extends AnimationEffect {
    constructor(target, keyframes, options) {
      super();
      const o = typeof options === "number" ? { duration: options } : options || {};
      const n = (v, d) => { v = v === undefined || v === "auto" ? d : +v; if (Number.isNaN(v)) throw new TypeError("Element.animate: Invalid timing value"); return v; };
      const t = { duration: n(o.duration, 0), delay: n(o.delay, 0), endDelay: n(o.endDelay, 0), iterations: n(o.iterations, 1), iterationStart: n(o.iterationStart, 0),
        easing: String(o.easing || "linear"), direction: String(o.direction || "normal"), fill: String(o.fill || "auto"), id: o.id };
      if (t.duration < 0 || t.iterations < 0) throw new TypeError("Element.animate: Timing values must not be negative");
      const css = keyframeCss(keyframes), hide = (k, value) => Object.defineProperty(this, k, { value, enumerable: false });
      hide("__rc_timing", t); hide("__rc_css", css); hide("__rc_pseudo", { "::before": 1, "::after": 2 }[o.pseudoElement] || 0);
      hide("__rc_props", [...new Set((css.match(/[{;][-\w]+(?=:)/g) || []).map(x => x.slice(1)))].filter(x => x !== "animation-timing-function"));
      hide("__rc_kf", keyframes);
      this.target = target; this.pseudoElement = o.pseudoElement || null; this.composite = o.composite || "replace"; this.iterationComposite = "replace";
    }
    getTiming() { const { id, ...t } = this.__rc_timing; return t; }
    getComputedTiming() {
      const t = this.getTiming(), active = t.duration ? t.duration * t.iterations : 0;
      if (t.fill === "auto") t.fill = "none";
      return Object.assign(t, { activeDuration: active, endTime: Math.max(0, t.delay + active + t.endDelay), localTime: null, progress: null, currentIteration: null });
    }
    updateTiming(o) { Object.assign(this.__rc_timing, o); }
    getKeyframes() { const k = this.__rc_kf; return k && typeof k[Symbol.iterator] === "function" ? Array.from(k, f => Object.assign({}, f)) : []; }
  }
  function startAnimation(el, keyframes, options) {
    const a = new Animation(new KeyframeEffect(el, keyframes, options));
    if (options && typeof options === "object" && options.id) a.id = String(options.id);
    a.play();
    return a;
  }
  H.hookAnimation = function (target, pseudo, kind, name, elapsed, id) {
    if (kind === "finish") { const a = ANIMATIONS.get(id); if (a && a.playState === "running") a.__rc_done(); return; }
    const t = wrap(target);
    if (!t) return;
    const init = { bubbles: true, cancelable: false, elapsedTime: elapsed, pseudoElement: ["", "::before", "::after"][pseudo] };
    if (kind.startsWith("animation")) init.animationName = name; else init.propertyName = name;
    for (const type of kind.startsWith("animation") ? [kind, "webkit" + kind[0].toUpperCase() + kind.slice(1).replace(/(start|end|iteration)$/, m => m[0].toUpperCase() + m.slice(1))] : kind === "transitionend" ? [kind, "webkitTransitionEnd"] : [kind]) {
      const ev = new (kind.startsWith("animation") ? G.AnimationEvent : G.TransitionEvent)(type, init);
      ev.__rc_trusted = true;
      t.dispatchEvent(ev);
    }
  };
  H.hookFetchDone = function (id, status, url, headers, body, error, type) {
    const p = FETCHES.get(id);
    if (!p) return;
    FETCHES.delete(id);
    p(status, url, headers, body, error, type);
  };
  const USER_ACTIVATION = { has: false, at: -1e9 };
  function activated() { USER_ACTIVATION.has = true; USER_ACTIVATION.at = performance.now(); if (AUDIO) AUDIO.activated(); }
  // Web Audio (js/audio.js), loaded when a page asks for its interfaces.
  let AUDIO = null;
  function loadAudio() {
    if (AUDIO) return AUDIO;
    H.used("audio");
    AUDIO = new Function("H", "P", H.audioScript())(H, {
      G, Event, EventTarget, DOMException, EVENTS, USER_ACTIVATION, MessageChannel, HTMLMediaElement, reportError, media: loadMedia,
      compiler: w => { const F = w.Function; if (NO_EVAL) noEval(w); return F; },
      fetchText: async u => { let r; H.fetchesWorklet(true); try { r = fetch(u, { credentials: "same-origin" }); } finally { H.fetchesWorklet(false); } r = await r; if (!r.ok) throw new Error("HTTP " + r.status); return r.text(); },
    });
    for (const [n, C] of Object.entries(AUDIO.ALL)) { markNatives(C); markNatives(C.prototype); Object.defineProperty(G, n, { value: C, writable: true, configurable: true, enumerable: false }); }
    return AUDIO;
  }
  H.hookPrint = before => { G.dispatchEvent(new Event(before ? "beforeprint" : "afterprint")); };
  // WebAssembly (js/wasm.js), loaded when a page asks for it.
  let WASM = null;
  function loadWasm() {
    if (WASM) return WASM;
    WASM = new Function("H", "P", H.wasmScript())(H, { G, Response, markNatives, mayCompile: error => { if (!H.cspWasm()) throw error("call to WebAssembly.Module() blocked by CSP"); } });
    Object.defineProperty(G, "WebAssembly", { value: WASM, writable: true, configurable: true, enumerable: false });
    return WASM;
  }
  // Mouse input, as Firefox fires it: pointer events before mouse events,
  // over/out and enter/leave with related targets, coordinates on all.
  let HOVER = null, LAST_X = 0, LAST_Y = 0, BUTTONS = 0;
  function uaMouse(C, t, type, x, y, extra) {
    const pointer = C === PointerEvent;
    const noBubble = /enter$|leave$/.test(type);
    const init = Object.assign({
      bubbles: !noBubble, cancelable: !noBubble && !/^(pointer(over|out|enter|leave)|mouseenter|mouseleave)$/.test(type) || /^(mouseover|mouseout)$/.test(type),
      composed: !noBubble, view: G, detail: 0, clientX: x, clientY: y, screenX: x + (G.mozInnerScreenX || 0), screenY: y + (G.mozInnerScreenY || 0),
      buttons: BUTTONS, movementX: 0, movementY: 0,
    }, extra);
    if (pointer) Object.assign(init, { pointerId: 0, pointerType: "mouse", isPrimary: true, width: 1, height: 1, pressure: BUTTONS ? 0.5 : 0 });
    const ev = new C(type, init);
    ev.__rc_trusted = true;
    return t.dispatchEvent(ev);
  }
  const chainOf = n => { const r = []; for (let x = n; x; x = x.parentNode) r.push(x); return r; };
  function mouseMove(t, x, y) {
    const mx = x - LAST_X, my = y - LAST_Y;
    LAST_X = x; LAST_Y = y;
    if (t !== HOVER) {
      const old = HOVER && HOVER.isConnected ? HOVER : null;
      HOVER = t;
      const oldChain = old ? chainOf(old) : [], newChain = chainOf(t);
      if (old) {
        uaMouse(PointerEvent, old, "pointerout", x, y, { relatedTarget: t });
        for (const n of oldChain) if (!newChain.includes(n)) uaMouse(PointerEvent, n, "pointerleave", x, y, { relatedTarget: t });
        uaMouse(MouseEvent, old, "mouseout", x, y, { relatedTarget: t });
        for (const n of oldChain) if (!newChain.includes(n)) uaMouse(MouseEvent, n, "mouseleave", x, y, { relatedTarget: t });
      }
      uaMouse(PointerEvent, t, "pointerover", x, y, { relatedTarget: old });
      for (const n of newChain.slice().reverse()) if (!oldChain.includes(n)) uaMouse(PointerEvent, n, "pointerenter", x, y, { relatedTarget: old });
      uaMouse(MouseEvent, t, "mouseover", x, y, { relatedTarget: old });
      for (const n of newChain.slice().reverse()) if (!oldChain.includes(n)) uaMouse(MouseEvent, n, "mouseenter", x, y, { relatedTarget: old });
    }
    uaMouse(PointerEvent, t, "pointermove", x, y, { movementX: mx, movementY: my });
    uaMouse(MouseEvent, t, "mousemove", x, y, { movementX: mx, movementY: my });
  }
  H.hookDispatch = function (target, type, init) {
    if (H.isWorker) return true;
    if (type === "__move") { const t = wrap(target); if (t) mouseMove(t, init.clientX, init.clientY); return true; }
    if (type === "__mediachange") { mediaRecheck(); return true; }
    if (type === "scroll" || type === "resize") ioSchedule(0);
    if (type === "resize") setTimeout(mediaRecheck, 0);
    const t = target === -1 ? G : target === -2 ? (DOC.__rc_focus || DOC.body || DOC) : wrap(target);
    if (!t) return true;
    let ev;
    if (/^(click|dblclick|mouse|contextmenu|auxclick|pointer)/.test(type)) {
      const x = init.clientX || 0, y = init.clientY || 0;
      if (/down$/.test(type)) BUTTONS = init.buttons || 1; else if (/up$/.test(type)) BUTTONS = 0;
      if (t !== HOVER && t.nodeType === 1) mouseMove(t, x, y);
      const extra = { button: init.button || 0, ctrlKey: !!init.ctrlKey, shiftKey: !!init.shiftKey, altKey: !!init.altKey, metaKey: !!init.metaKey,
        detail: /^(click|dblclick|auxclick|mousedown|mouseup)$/.test(type) ? (type === "dblclick" ? 2 : 1) : 0 };
      if (/^(click|mousedown|mouseup|pointerdown|pointerup)$/.test(type)) activated();
      if (type === "pointerdown" && OPEN_POPOVERS.length) lightDismiss(t);
      if (type === "mouseup" || type === "dblclick") setTimeout(selAfterInput, 0);
      return uaMouse(/^pointer/.test(type) ? PointerEvent : MouseEvent, t, type, x, y, extra);
    }
    if (/^pointer/.test(type)) ev = new PointerEvent(type, init);
    else if (/^key/.test(type)) { ev = new KeyboardEvent(type, init); if (type === "keydown") setTimeout(selAfterInput, 0); }
    else if (/^(focus|blur)/.test(type)) ev = new FocusEvent(type, init);
    else if (type === "input" || type === "beforeinput") ev = new InputEvent(type, Object.assign({ inputType: "insertText" }, init));
    else ev = new Event(type, init);
    ev.__rc_trusted = true;
    if (/^(click|mousedown|mouseup|pointerdown|pointerup|keydown|keyup|touchend)$/.test(type)) activated();
    if (type === "keydown" && init.key === "Escape" && (OPEN_POPOVERS.length || MODALS.length)) {
      const r = t.dispatchEvent(ev);
      if (r) escapeTopLayer();
      return r;
    }
    // navigation timing
    if (type === "DOMContentLoaded" && target === 0) {
      PERF_TIMES.domInteractive = PERF_TIMES.domContentLoadedEventStart = H.now();
      const r = t.dispatchEvent(ev);
      PERF_TIMES.domContentLoadedEventEnd = H.now();
      // Media elements from the markup start loading (their <source>
      // children are parsed by now) even if no script touches them.
      setTimeout(() => {
        for (const el of DOC.querySelectorAll("video, audio")) {
          try {
            if ((el.getAttribute("preload") || "").toLowerCase() === "none" && !el.hasAttribute("autoplay")) continue;
            if (el.networkState === 0) el.load();
          } catch (e) { reportError(e); }
        }
      }, 0);
      return r;
    }
    if (type === "load" && target === -1) {
      PERF_TIMES.domComplete = PERF_TIMES.loadEventStart = H.now();
      const r = t.dispatchEvent(ev);
      PERF_TIMES.loadEventEnd = H.now();
      PERF_ENTRY.get(NAV_ENTRY).duration = PERF_TIMES.loadEventEnd;
      return r;
    }
    return t.dispatchEvent(ev);
  };
  // Keyboard focus moved by the browser (a click or Tab into a text field).
  H.hookFocus = function (id) { focusTo(id < 0 ? null : wrap(id)); };
  // Keyboard activation (Enter/Space on a focused link or button).
  H.hookActivate = function (id) { const e = wrap(id); if (e) e.click(); };
  H.hookScriptEvent = function (id, ok) {
    const el = wrap(id);
    if (el) el.dispatchEvent(new Event(ok ? "load" : "error"));
  };
  H.hookReportError = reportError;

  // ---------------------------------------------------------------------
  // fetch / XMLHttpRequest (GET via the browser's loader)
  // ---------------------------------------------------------------------
  const FETCHES = new Map();
  class Headers {
    constructor(init) { this.__rc_h = new Map(); if (init) { if (init instanceof Headers) init.forEach((v, k) => this.set(k, v)); else if (Array.isArray(init)) for (const [k, v] of init) this.append(k, v); else for (const k of Object.keys(init)) this.append(k, init[k]); } }
    get(k) { const v = this.__rc_h.get(String(k).toLowerCase()); return v === undefined ? null : v; }
    set(k, v) { this.__rc_h.set(String(k).toLowerCase(), String(v)); }
    append(k, v) { k = String(k).toLowerCase(); const o = this.__rc_h.get(k); this.__rc_h.set(k, o === undefined ? String(v) : o + ", " + v); }
    has(k) { return this.__rc_h.has(String(k).toLowerCase()); }
    delete(k) { this.__rc_h.delete(String(k).toLowerCase()); }
    forEach(f, t) { for (const [k, v] of this.__rc_h) f.call(t, v, k, this); }
    entries() { return this.__rc_h.entries(); } keys() { return this.__rc_h.keys(); } values() { return this.__rc_h.values(); }
    [Symbol.iterator]() { return this.__rc_h.entries(); }
  }
  // Streams of chunks, without byte readers.
  class ReadableStreamDefaultController {
    constructor(k, s) { if (k !== CV_KEY) illegal(); hidden(this, "__rc_s", s); }
    get desiredSize() { const s = this.__rc_s; return s.state === "errored" ? null : s.state === "closed" ? 0 : s.high - s.queue.length; }
    enqueue(v) { const s = this.__rc_s; if (s.state !== "readable" || s.closing) throw new TypeError("Cannot enqueue a chunk into a closed stream"); if (s.waiting.length) s.waiting.shift().resolve({ done: false, value: v }); else s.queue.push(v); streamPull(s); }
    close() { const s = this.__rc_s; if (s.state !== "readable" || s.closing) throw new TypeError("The stream is already closed"); s.closing = true; if (!s.queue.length) streamEnd(s); }
    error(e) { const s = this.__rc_s; if (s.state !== "readable") return; s.state = "errored"; s.error = e; s.queue = []; for (const w of s.waiting.splice(0)) w.reject(e); s.fail(e); }
  }
  const streamEnd = s => { s.state = "closed"; for (const w of s.waiting.splice(0)) w.resolve({ done: true, value: undefined }); s.finish(); };
  const streamPull = s => {
    if (!s.started || s.state !== "readable" || s.closing || !s.source.pull || (!s.waiting.length && s.queue.length >= s.high)) return;
    if (s.pulling) { s.again = true; return; }
    s.pulling = true;
    new Promise(r => r(s.source.pull(s.controller))).then(() => { s.pulling = false; if (s.again) { s.again = false; streamPull(s); } }, e => s.controller.error(e));
  };
  const streamCancel = (s, why) => { if (s.state === "errored") return Promise.reject(s.error); if (s.state === "closed") return Promise.resolve(); s.queue = []; streamEnd(s); return new Promise(r => r(s.source.cancel && s.source.cancel(why))).then(() => undefined); };
  class ReadableStreamDefaultReader {
    constructor(stream) { const s = stream.__rc_s; if (s.reader) throw new TypeError("The stream is already locked"); s.reader = this; hidden(this, "__rc_s", s); }
    get closed() { return this.__rc_s ? this.__rc_s.closed : Promise.reject(new TypeError("The reader was released")); }
    read() {
      const s = this.__rc_s; if (!s) return Promise.reject(new TypeError("The reader was released"));
      if (s.queue.length) { const value = s.queue.shift(); if (s.closing && !s.queue.length) streamEnd(s); else streamPull(s); return Promise.resolve({ done: false, value }); }
      if (s.state === "closed") return Promise.resolve({ done: true, value: undefined }); if (s.state === "errored") return Promise.reject(s.error);
      return new Promise((resolve, reject) => { s.waiting.push({ resolve, reject }); streamPull(s); });
    }
    releaseLock() { const s = this.__rc_s; if (!s) return; s.reader = null; for (const w of s.waiting.splice(0)) w.reject(new TypeError("The reader was released")); this.__rc_s = null; }
    cancel(why) { return this.__rc_s ? streamCancel(this.__rc_s, why) : Promise.reject(new TypeError("The reader was released")); }
  }
  class ReadableStream {
    constructor(source, strategy) {
      const s = { source: source || {}, high: strategy && strategy.highWaterMark !== undefined ? +strategy.highWaterMark : 1, queue: [], waiting: [], state: "readable", closing: false, started: false, pulling: false, again: false, reader: null, error: undefined };
      s.closed = new Promise((a, b) => { s.finish = a; s.fail = b; }); s.closed.catch(() => {});
      hidden(this, "__rc_s", s); s.controller = new ReadableStreamDefaultController(CV_KEY, s);
      const r = s.source.start ? s.source.start(s.controller) : undefined;
      Promise.resolve(r).then(() => { s.started = true; streamPull(s); }, e => s.controller.error(e));
    }
    get locked() { return !!this.__rc_s.reader; }
    getReader() { return new ReadableStreamDefaultReader(this); }
    cancel(why) { return this.locked ? Promise.reject(new TypeError("The stream is locked")) : streamCancel(this.__rc_s, why); }
    tee() {
      const rd = this.getReader(), out = []; let busy = false, dropped = 0;
      const pull = () => { if (busy) return; busy = true; return rd.read().then(({ done, value }) => { busy = false; for (const c of out) try { if (done) c.close(); else c.enqueue(value); } catch (e) {} }, e => { for (const c of out) c.error(e); }); };
      const make = () => new ReadableStream({ start(c) { out.push(c); }, pull, cancel(why) { if (++dropped === 2) return rd.cancel(why); } });
      return [make(), make()];
    }
    async pipeTo(to, { preventClose, preventAbort, preventCancel, signal } = {}) {
      const rd = this.getReader(), w = to.getWriter(); let stop; const aborted = new Promise((_, no) => { stop = () => no(signal.reason); }); aborted.catch(() => {});
      if (signal) { if (signal.aborted) stop(); else signal.addEventListener("abort", stop); }
      try {
        for (;;) {
          await Promise.race([w.ready, aborted]);
          let r; try { r = await Promise.race([rd.read(), aborted, w.closed.then(() => { throw new TypeError("The destination is closed"); })]); } catch (e) { if (this.__rc_s.state === "errored") { if (!preventAbort) await w.abort(e).catch(() => {}); } else { if (!preventCancel) await rd.cancel(e).catch(() => {}); if (signal && signal.aborted && !preventAbort) await w.abort(e).catch(() => {}); } throw e; }
          if (r.done) break; w.write(r.value).catch(() => {});
        }
        if (!preventClose) await w.close();
      } finally { if (signal) signal.removeEventListener("abort", stop); rd.releaseLock(); w.releaseLock(); }
    }
    pipeThrough(t, o) { this.pipeTo(t.writable, o).catch(() => {}); return t.readable; }
    static from(l) { const i = l[Symbol.asyncIterator] ? l[Symbol.asyncIterator]() : l[Symbol.iterator](); return new ReadableStream({ async pull(c) { const { done, value } = await i.next(); if (done) c.close(); else c.enqueue(await value); }, async cancel(why) { if (i.return) await i.return(why); } }, { highWaterMark: 0 }); }
    async *values() { const rd = this.getReader(); try { for (;;) { const { done, value } = await rd.read(); if (done) return; yield value; } } finally { rd.releaseLock(); } }
    [Symbol.asyncIterator]() { return this.values(); }
  }
  // Where chunks go, one at a time.
  class WritableStreamDefaultController {
    constructor(k, s) { if (k !== CV_KEY) illegal(); hidden(this, "__rc_s", s); }
    get signal() { return this.__rc_s.stop.signal; }
    error(e) { sinkFail(this.__rc_s, e); }
  }
  const later = () => { const p = {}; p.promise = new Promise((a, b) => { p.resolve = a; p.reject = b; }); p.promise.catch(() => {}); return p; };
  const sinkFail = (s, e) => { if (s.state === "errored" || s.state === "closed") return; s.state = "errored"; s.error = e; for (const q of s.queue.splice(0)) q.done.reject(e); s.ready.reject(e); if (s.ready.settled) { s.ready = later(); s.ready.reject(e); } s.closed.reject(e); };
  const sinkReady = s => { const room = s.high - s.size > 0; if (room && !s.ready.settled) { s.ready.settled = true; s.ready.resolve(); } else if (!room && s.ready.settled) s.ready = later(); };
  const sinkNext = s => {
    if (s.busy || !s.started || !s.queue.length || s.state === "errored") return;
    const q = s.queue.shift(); s.busy = true;
    new Promise(r => r(q.close ? s.sink.close && s.sink.close() : s.sink.write && s.sink.write(q.chunk, s.controller))).then(() => {
      s.busy = false; if (q.close && s.state !== "errored") { s.state = "closed"; s.closed.resolve(); } else s.size -= q.size; q.done.resolve(); if (s.state === "writable") sinkReady(s); sinkNext(s);
    }, e => { s.busy = false; q.done.reject(e); sinkFail(s, e); });
  };
  const sinkClose = s => { if (s.state === "errored") return Promise.reject(s.error); if (s.state !== "writable") return Promise.reject(new TypeError("The stream is already closing")); s.state = "closing"; const done = later(); s.queue.push({ close: true, done }); sinkNext(s); return done.promise; };
  const sinkAbort = async (s, why) => { if (s.state === "errored" || s.state === "closed") return; s.stop.abort(why); sinkFail(s, why); if (s.sink.abort) await s.sink.abort(why); };
  class WritableStreamDefaultWriter {
    constructor(stream) { const s = stream.__rc_s; if (s.writer) throw new TypeError("The stream is already locked"); s.writer = this; hidden(this, "__rc_s", s); }
    get closed() { return this.__rc_s ? this.__rc_s.closed.promise : Promise.reject(new TypeError("The writer was released")); }
    get ready() { return this.__rc_s ? this.__rc_s.ready.promise : Promise.reject(new TypeError("The writer was released")); }
    get desiredSize() { const s = this.__rc_s; if (!s) throw new TypeError("The writer was released"); return s.state === "errored" ? null : s.state === "closed" ? 0 : s.high - s.size; }
    write(chunk) {
      const s = this.__rc_s; if (!s) return Promise.reject(new TypeError("The writer was released")); if (s.state === "errored") return Promise.reject(s.error); if (s.state !== "writable") return Promise.reject(new TypeError("The stream is closed"));
      let size; try { size = s.measure ? +s.measure(chunk) : 1; } catch (e) { sinkFail(s, e); return Promise.reject(e); }
      const done = later(); s.size += size; s.queue.push({ chunk, size, done }); sinkReady(s); sinkNext(s); return done.promise;
    }
    close() { return this.__rc_s ? sinkClose(this.__rc_s) : Promise.reject(new TypeError("The writer was released")); }
    abort(why) { return this.__rc_s ? sinkAbort(this.__rc_s, why) : Promise.reject(new TypeError("The writer was released")); }
    releaseLock() { if (this.__rc_s) this.__rc_s.writer = null; this.__rc_s = null; }
  }
  class WritableStream {
    constructor(sink, strategy) {
      const s = { sink: sink || {}, high: strategy && strategy.highWaterMark !== undefined ? +strategy.highWaterMark : 1, measure: strategy && strategy.size, size: 0, queue: [], state: "writable", busy: false, started: false, writer: null, stop: new AbortController(), closed: later(), ready: later() };
      hidden(this, "__rc_s", s); s.controller = new WritableStreamDefaultController(CV_KEY, s); sinkReady(s);
      const r = s.sink.start ? s.sink.start(s.controller) : undefined; Promise.resolve(r).then(() => { s.started = true; sinkNext(s); }, e => sinkFail(s, e));
    }
    get locked() { return !!this.__rc_s.writer; }
    getWriter() { return new WritableStreamDefaultWriter(this); }
    close() { return this.locked ? Promise.reject(new TypeError("The stream is locked")) : sinkClose(this.__rc_s); }
    abort(why) { return this.locked ? Promise.reject(new TypeError("The stream is locked")) : sinkAbort(this.__rc_s, why); }
  }
  class TransformStreamDefaultController {
    constructor(k, s) { if (k !== CV_KEY) illegal(); hidden(this, "__rc_s", s); }
    get desiredSize() { return this.__rc_s.out.desiredSize; } enqueue(v) { this.__rc_s.wanted = false; this.__rc_s.out.enqueue(v); }
    error(e) { this.__rc_s.out.error(e); this.__rc_s.into.error(e); } terminate() { const s = this.__rc_s; s.out.close(); s.into.error(new TypeError("The stream was terminated")); }
  }
  class TransformStream {
    constructor(t, inner, outer) {
      t = t || {}; const s = { out: null, into: null, wake: null }, c = new TransformStreamDefaultController(CV_KEY, s); let begun;
      // Writing waits until the other side wants more.
      const room = async () => { while (s.out.desiredSize !== null && s.out.desiredSize <= 0 && !s.wanted) await new Promise(f => { s.wake = f; }); };
      const readable = new ReadableStream({ start(o) { s.out = o; }, pull() { s.wanted = true; if (s.wake) { s.wake(); s.wake = null; } }, async cancel(why) { s.into.error(why); if (t.cancel) await t.cancel(why); } }, outer || { highWaterMark: 0 });
      const writable = new WritableStream({ start(i) { s.into = i; return begun = Promise.resolve(t.start ? t.start(c) : undefined); },
        async write(v) { await room(); try { if (t.transform) await t.transform(v, c); else c.enqueue(v); } catch (e) { s.out.error(e); throw e; } },
        async close() { try { if (t.flush) await t.flush(c); } catch (e) { s.out.error(e); throw e; } if (s.out.desiredSize !== null) try { s.out.close(); } catch (e) {} },
        async abort(why) { s.out.error(why); if (t.cancel) await t.cancel(why); } }, inner);
      hidden(this, "__rc_io", [readable, writable]);
    }
    get readable() { return this.__rc_io[0]; } get writable() { return this.__rc_io[1]; }
  }
  // A transform with a name of its own.
  const through = (o, t) => { const s = new TransformStream(t); hidden(o, "__rc_io", s.__rc_io); };
  class TextDecoderStream {
    constructor(label, o) { const d = new TextDecoder(label, o); hidden(this, "__rc_d", d); through(this, { transform(b, c) { const t = d.decode(b, { stream: true }); if (t) c.enqueue(t); }, flush(c) { const t = d.decode(); if (t) c.enqueue(t); } }); }
    get encoding() { return this.__rc_d.encoding; } get fatal() { return this.__rc_d.fatal; } get ignoreBOM() { return this.__rc_d.ignoreBOM; } get readable() { return this.__rc_io[0]; } get writable() { return this.__rc_io[1]; }
  }
  class TextEncoderStream {
    constructor() {
      let half = ""; // the first part of a surrogate pair
      through(this, { transform(t, c) { t = half + String(t); half = ""; const l = t.charCodeAt(t.length - 1); if (l >= 0xd800 && l < 0xdc00) { half = t.slice(-1); t = t.slice(0, -1); } if (t) c.enqueue(utf8Encode(t)); }, flush(c) { if (half) c.enqueue(new Uint8Array([0xef, 0xbf, 0xbd])); } });
    }
    get encoding() { return "utf-8"; } get readable() { return this.__rc_io[0]; } get writable() { return this.__rc_io[1]; }
  }
  const zip = (o, format, pack) => {
    if (!["gzip", "deflate", "deflate-raw"].includes(format)) throw new TypeError(`'${format}' is not a valid CompressionFormat`);
    const id = H.zipNew(format, pack), push = (b, end, c) => { const r = H.zipPush(id, b, end); if (!r) throw new TypeError("The compressed data is not valid"); if (r.length) c.enqueue(r); };
    // In small pieces: a little data can unpack to a lot.
    through(o, { transform(v, c) { const b = toBytes(v); for (let i = 0; i < b.length; i += 16384) push(b.slice(i, i + 16384), false, c); }, flush(c) { push(new Uint8Array(0), true, c); }, cancel() { H.zipPush(id, new Uint8Array(0), true); } });
  };
  class CompressionStream { constructor(f) { zip(this, String(f), true); } get readable() { return this.__rc_io[0]; } get writable() { return this.__rc_io[1]; } }
  class DecompressionStream { constructor(f) { zip(this, String(f), false); } get readable() { return this.__rc_io[0]; } get writable() { return this.__rc_io[1]; } }
  class CountQueuingStrategy { constructor(o) { hidden(this, "__rc_n", +o.highWaterMark); } get highWaterMark() { return this.__rc_n; } get size() { return () => 1; } }
  class ByteLengthQueuingStrategy { constructor(o) { hidden(this, "__rc_n", +o.highWaterMark); } get highWaterMark() { return this.__rc_n; } get size() { return c => c.byteLength; } }
  // The bytes as a stream of one chunk.
  const streamOf = b => new ReadableStream({ start(c) { if (b.length) c.enqueue(b); c.close(); } });
  class Response {
    // __rc_body is a string (text responses) or a Uint8Array (binary ones).
    constructor(body, init) { init = init || {}; const stream = body && typeof body.getReader === "function" ? body : null; hidden(this, "__rc_stream", stream); this.__rc_body = body == null || stream ? "" : body instanceof ArrayBuffer || ArrayBuffer.isView(body) || body instanceof Blob ? toBytes(body).slice() : String(body); this.status = init.status === undefined ? 200 : init.status; this.statusText = init.statusText || ""; this.headers = new Headers(init.headers); this.url = init.url || ""; this.ok = this.status >= 200 && this.status < 300; this.redirected = false; this.type = "basic"; this.bodyUsed = false; }
    __rc_text() { return typeof this.__rc_body === "string" ? this.__rc_body : utf8Decode(this.__rc_body); }
    __rc_bytes() { return typeof this.__rc_body === "string" ? utf8Encode(this.__rc_body) : this.__rc_body; }
    // Read a stream body to its end; the rest then works on the bytes.
    async __rc_all() {
      if (this.bodyUsed) throw new TypeError("Response body is already used");
      this.bodyUsed = true; const st = this.__rc_stream; if (!st) return;
      const parts = []; let n = 0;
      for (const rd = st.getReader(); ;) { const { done, value } = await rd.read(); if (done) break; const b = toBytes(value); parts.push(b); n += b.length; }
      const all = new Uint8Array(n); n = 0; for (const b of parts) { all.set(b, n); n += b.length; }
      this.__rc_body = all; hidden(this, "__rc_stream", null);
    }
    async text() { await this.__rc_all(); return this.__rc_text(); }
    async json() { await this.__rc_all(); return JSON.parse(this.__rc_text()); }
    async arrayBuffer() { await this.__rc_all(); return this.__rc_bytes().slice().buffer; }
    async bytes() { await this.__rc_all(); return this.__rc_bytes().slice(); }
    async blob() { await this.__rc_all(); return new Blob([this.__rc_bytes()], { type: this.headers.get("content-type") || "" }); }
    get body() { if (!this.__rc_stream) hidden(this, "__rc_stream", streamOf(this.__rc_bytes())); return this.__rc_stream; }
    clone() { let b = this.__rc_body; if (this.__rc_stream) { const [x, y] = this.__rc_stream.tee(); hidden(this, "__rc_stream", x); b = y; } return new Response(b, { status: this.status, headers: this.headers, url: this.url }); }
    static json(d, i) { return new Response(JSON.stringify(d), Object.assign({ headers: { "content-type": "application/json" } }, i)); }
    static error() { return new Response("", { status: 0 }); }
  }
  function bodyText(b, headers) {
    if (b === undefined || b === null) return undefined;
    if (typeof b === "string") { if (!headers.has("content-type")) headers.set("content-type", "text/plain;charset=UTF-8"); return b; }
    if (b instanceof URLSearchParams) { if (!headers.has("content-type")) headers.set("content-type", "application/x-www-form-urlencoded;charset=UTF-8"); return b.toString(); }
    if (b instanceof FormData) { const [bytes, mark] = multipart(b); if (!headers.has("content-type")) headers.set("content-type", "multipart/form-data; boundary=" + mark); return bytes; }
    if (b instanceof Blob) { if (!headers.has("content-type") && b.type) headers.set("content-type", b.type); return b.__rc_b; }
    if (b instanceof ArrayBuffer || ArrayBuffer.isView(b)) return toBytes(b).slice();
    return String(b);
  }
  class Request {
    constructor(input, init) {
      init = init || {};
      const src = input instanceof Request ? input : null;
      this.url = src ? src.url : new URL(String(input), DOC.baseURI).href;
      this.method = (init.method || (src && src.method) || "GET").toUpperCase();
      this.headers = new Headers(init.headers || (src && src.headers));
      this.signal = init.signal || (src && src.signal) || null;
      this.credentials = init.credentials || (src && src.credentials) || "same-origin";
      this.mode = init.mode || (src && src.mode) || "cors";
      if (this.mode === "navigate") throw new TypeError("Request: mode 'navigate' is not allowed");
      this.cache = String(init.cache || (src && src.cache) || "default");
      if (!/^(default|no-store|reload|no-cache|force-cache|only-if-cached)$/.test(this.cache)) throw new TypeError("Request: '" + this.cache + "' is not a valid cache mode");
      if (this.cache === "only-if-cached" && this.mode !== "same-origin") throw new TypeError("Request: cache 'only-if-cached' needs mode 'same-origin'");
      if (this.mode === "no-cors" && !/^(GET|HEAD|POST)$/.test(this.method)) throw new TypeError("Request: method " + this.method + " needs CORS");
      this.__rc_body = bodyText(init.body !== undefined ? init.body : src ? src.__rc_body : undefined, this.headers);
    }
    clone() { return new Request(this); }
    text() { return Promise.resolve(this.__rc_body || ""); }
    json() { return this.text().then(JSON.parse); }
  }
  class AbortSignal extends EventTarget {
    constructor() { super(); this.aborted = false; this.reason = undefined; this.onabort = null; }
    throwIfAborted() { if (this.aborted) throw this.reason; }
    static abort(r) { const c = new AbortController(); c.abort(r); return c.signal; }
    static timeout(ms) { const c = new AbortController(); setTimeout(() => c.abort(new DOMException("timeout", "TimeoutError")), ms); return c.signal; }
    static any(s) { const c = new AbortController(); for (const x of s) x.addEventListener("abort", () => c.abort(x.reason)); return c.signal; }
  }
  class AbortController {
    constructor() { this.signal = new AbortSignal(); }
    abort(r) { if (this.signal.aborted) return; this.signal.aborted = true; this.signal.reason = r === undefined ? new DOMException("aborted", "AbortError") : r; this.signal.dispatchEvent(new Event("abort")); }
  }
  function fetch(input, init) {
    const req = input instanceof Request ? input : new Request(input, init);
    return new Promise((resolve, reject) => {
      if (req.signal && req.signal.aborted) return reject(req.signal.reason);
      if (req.url.startsWith("blob:")) {
        const b = BLOB_URLS.get(req.url);
        return b ? resolve(new Response(b.__rc_b, { status: 200, url: req.url, headers: { "content-type": b.type } })) : reject(new TypeError("Failed to fetch"));
      }
      const hdrs = []; req.headers.forEach((v, k) => hdrs.push([k, v]));
      const body = req.method === "GET" || req.method === "HEAD" || req.__rc_body === undefined ? undefined : toBytes(req.__rc_body);
      const id = H.fetchStart(req.url, req.method, hdrs, body, String(req.mode), String(req.credentials), req.cache);
      if (id < 0) return reject(new TypeError("Failed to fetch"));
      if (req.signal) req.signal.addEventListener("abort", () => { if (FETCHES.delete(id)) reject(req.signal.reason); });
      FETCHES.set(id, (status, url, headers, body, error, type) => {
        // Why is for the console only: it would tell pages about other sites.
        if (error) { console.error("Request to " + req.url + " failed: " + error); return reject(new TypeError("NetworkError when attempting to fetch resource.")); }
        const r = new Response(body, { status, url, headers }); r.type = type; resolve(r);
      });
    });
  }
  // WebSocket: the connection runs natively on its own thread; events
  // arrive through hookWs.
  const SOCKETS = new Map();
  const WS_STATES = { CONNECTING: 0, OPEN: 1, CLOSING: 2, CLOSED: 3 };
  class WebSocket extends EventTarget {
    constructor(url, protocols) {
      super();
      if (arguments.length < 1) throw new TypeError("WebSocket constructor: At least 1 argument required, but only 0 passed");
      let u;
      try { u = new URL(String(url), DOC.baseURI); } catch (e) { throw new DOMException("The URL '" + url + "' is invalid.", "SyntaxError"); }
      if (u.protocol === "http:") u.protocol = "ws:"; else if (u.protocol === "https:") u.protocol = "wss:";
      if (u.protocol !== "ws:" && u.protocol !== "wss:") throw new DOMException("The URL's scheme must be either 'ws' or 'wss'.", "SyntaxError");
      if (u.hash) throw new DOMException("The URL contains a fragment identifier ('" + u.hash + "').", "SyntaxError");
      const list = protocols === undefined ? [] : (typeof protocols === "string" ? [protocols] : Array.from(protocols, String));
      if (new Set(list).size !== list.length || list.some(p => !/^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/.test(p))) throw new DOMException("An invalid or illegal string was specified", "SyntaxError");
      this.__rc_url = u.href; this.__rc_state = 0; this.__rc_protocol = ""; this.__rc_ext = ""; this.__rc_buffered = 0;
      this.__rc_binaryType = "blob";
      this.onopen = this.onmessage = this.onerror = this.onclose = null;
      this.__rc_id = H.wsOpen(u.href, list);
      if (this.__rc_id < 0) {
        this.__rc_state = 3;
        setTimeout(() => { this.dispatchEvent(new Event("error")); this.dispatchEvent(makeEvent("CloseEvent", "close", { code: 1006, reason: "", wasClean: false })); }, 0);
      } else SOCKETS.set(this.__rc_id, this);
    }
    get url() { return this.__rc_url; }
    get readyState() { return this.__rc_state; }
    get protocol() { return this.__rc_protocol; }
    get extensions() { return this.__rc_ext; }
    get bufferedAmount() { return this.__rc_buffered; }
    get binaryType() { return this.__rc_binaryType; }
    set binaryType(v) { if (v === "blob" || v === "arraybuffer") this.__rc_binaryType = v; }
    send(data) {
      if (this.__rc_state === 0) throw new DOMException("An attempt was made to use an object that is not, or is no longer, usable", "InvalidStateError");
      if (arguments.length < 1) throw new TypeError("WebSocket.send: At least 1 argument required, but only 0 passed");
      let n;
      if (typeof data === "string") n = utf8Encode(data).length;
      else n = toBytes(data).length;
      if (this.__rc_state !== 1) { this.__rc_buffered += n; return; }
      if (typeof data === "string") H.wsSendText(this.__rc_id, data);
      else H.wsSendBytes(this.__rc_id, Array.from(toBytes(data)));
    }
    close(code, reason) {
      if (code !== undefined) { code = code | 0; if (code !== 1000 && (code < 3000 || code > 4999)) throw new DOMException("The code must be either 1000, or between 3000 and 4999. " + code + " is neither.", "InvalidAccessError"); }
      reason = reason === undefined ? "" : String(reason);
      if (utf8Encode(reason).length > 123) throw new DOMException("The close reason must not be greater than 123 UTF-8 bytes.", "SyntaxError");
      if (this.__rc_state >= 2) return;
      this.__rc_state = 2;
      if (this.__rc_id >= 0) H.wsClose(this.__rc_id, code === undefined ? 1000 : code, reason);
    }
  }
  for (const [k, v] of Object.entries(WS_STATES)) { Object.defineProperty(WebSocket, k, { value: v, enumerable: true }); Object.defineProperty(WebSocket.prototype, k, { value: v, enumerable: true }); }
  H.hookWs = function (id, kind, a, b, c) {
    const ws = SOCKETS.get(id);
    if (!ws) return;
    switch (kind) {
      case "open":
        if (ws.__rc_state !== 0) return;
        ws.__rc_state = 1; ws.__rc_protocol = a || ""; ws.__rc_ext = b || "";
        ws.dispatchEvent(new Event("open"));
        break;
      case "text":
        if (ws.__rc_state !== 1) return;
        ws.dispatchEvent(new MessageEvent("message", { data: a, origin: new URL(ws.__rc_url).origin }));
        break;
      case "binary": {
        if (ws.__rc_state !== 1) return;
        const data = ws.__rc_binaryType === "arraybuffer" ? a : new Blob([a]);
        ws.dispatchEvent(new MessageEvent("message", { data, origin: new URL(ws.__rc_url).origin }));
        break;
      }
      case "error":
        ws.dispatchEvent(new Event("error"));
        break;
      case "close":
        SOCKETS.delete(id);
        ws.__rc_state = 3;
        ws.dispatchEvent(makeEvent("CloseEvent", "close", { code: a, reason: b || "", wasClean: !!c }));
        break;
    }
  };
  class XMLHttpRequest extends EventTarget {
    constructor() { super(); this.__rc_v_readyState = 0; this.__rc_v_status = 0; this.__rc_v_statusText = ""; this.__rc_v_responseText = ""; this.__rc_v_response = ""; this.responseType = ""; this.__rc_v_responseURL = ""; this.timeout = 0; this.withCredentials = false; this.__rc_h = {}; this.upload = new EventTarget(); }
    open(method, url, async = true) { this.__rc_sync = !async; this.__rc_m = String(method).toUpperCase(); this.__rc_u = new URL(url, DOC.baseURI).href; this.__rc_v_readyState = 1; this.__rc_fire("readystatechange"); }
    setRequestHeader(k, v) { this.__rc_h[k] = v; }
    getResponseHeader(k) { return this.__rc_rh ? this.__rc_rh.get(k) : null; }
    getAllResponseHeaders() { return this.__rc_rh ? [...this.__rc_rh].map(([k, v]) => k + ": " + v + "\r\n").sort().join("") : ""; }
    overrideMimeType() {}
    abort() { this.__rc_aborted = true; }
    __rc_fire(t) { this.dispatchEvent(new ProgressEvent(t)); }
    send(body) {
      if (this.__rc_sync) {
        const req = new Request(this.__rc_u, { method: this.__rc_m, headers: this.__rc_h, body: /^(GET|HEAD)$/.test(this.__rc_m) || body == null ? undefined : body });
        const r = H.fetchSync(this.__rc_u, this.__rc_m, [...req.headers], req.__rc_body === undefined ? undefined : toBytes(req.__rc_body), "cors", this.withCredentials ? "include" : "same-origin");
        this.__rc_v_readyState = 4;
        if (typeof r === "string") { console.error("Request to " + this.__rc_u + " failed: " + r); throw new DOMException("A network error occurred.", "NetworkError"); }
        const bytes = new Uint8Array(r[3]), headers = new Headers(r[2]);
        this.__rc_take({ status: r[0], url: r[1], headers, __rc_bytes: () => bytes, __rc_text: () => utf8Decode(bytes) });
        return;
      }
      fetch(this.__rc_u, { credentials: this.withCredentials ? "include" : "same-origin", method: this.__rc_m, headers: this.__rc_h, body: this.__rc_m === "GET" || this.__rc_m === "HEAD" ? undefined : body }).then(r => Promise.resolve().then(() => {
        if (this.__rc_aborted) return;
        this.__rc_take(r);
      }), e => { if (this.__rc_aborted) return; this.__rc_v_readyState = 4; this.__rc_fire("readystatechange"); this.__rc_fire("error"); this.__rc_fire("loadend"); });
    }
    __rc_take(r) {
        this.__rc_v_status = r.status; this.__rc_v_responseURL = r.url; this.__rc_rh = r.headers; this.__rc_ct = r.headers.get("content-type");
        const rt = this.responseType;
        if (rt === "arraybuffer") this.__rc_v_response = r.__rc_bytes().slice().buffer;
        else if (rt === "blob") this.__rc_v_response = new Blob([r.__rc_bytes()], { type: this.__rc_ct || "" });
        else {
          const t = r.__rc_text();
          this.__rc_v_responseText = t;
          this.__rc_v_response = rt === "json" ? (() => { try { return JSON.parse(t); } catch (e) { return null; } })() : t;
        }
        this.__rc_v_readyState = 4; this.__rc_fire("readystatechange"); this.__rc_fire("load"); this.__rc_fire("loadend");
    }
  }
  for (const k of ["readyState", "status", "statusText", "responseText", "response", "responseURL"]) Object.defineProperty(XMLHttpRequest.prototype, k, { get: { [k]() { return this["__rc_v_" + k]; } }[k], configurable: true, enumerable: true });
  XMLHttpRequest.UNSENT = 0; XMLHttpRequest.OPENED = 1; XMLHttpRequest.HEADERS_RECEIVED = 2; XMLHttpRequest.LOADING = 3; XMLHttpRequest.DONE = 4;

  // ---------------------------------------------------------------------
  // URL, encoding, misc globals
  // ---------------------------------------------------------------------
  class URLSearchParams {
    constructor(init) {
      this.__rc_l = [];
      if (init instanceof URLSearchParams) this.__rc_l = init.__rc_l.slice();
      else if (typeof init === "string") { for (const p of init.replace(/^\?/, "").split("&")) { if (!p) continue; const i = p.indexOf("="); const d = s => { try { return decodeURIComponent(s.replace(/\+/g, " ")); } catch (e) { return s; } }; this.__rc_l.push(i < 0 ? [d(p), ""] : [d(p.slice(0, i)), d(p.slice(i + 1))]); } }
      else if (Array.isArray(init)) this.__rc_l = init.map(([k, v]) => [String(k), String(v)]);
      else if (init && typeof init === "object") for (const k of Object.keys(init)) this.__rc_l.push([k, String(init[k])]);
    }
    get(k) { const e = this.__rc_l.find(x => x[0] === k); return e ? e[1] : null; }
    getAll(k) { return this.__rc_l.filter(x => x[0] === k).map(x => x[1]); }
    has(k) { return this.__rc_l.some(x => x[0] === k); }
    set(k, v) { const i = this.__rc_l.findIndex(x => x[0] === k); if (i < 0) this.__rc_l.push([k, String(v)]); else { this.__rc_l[i][1] = String(v); this.__rc_l = this.__rc_l.filter((x, j) => x[0] !== k || j === i); } this.__rc_u && this.__rc_u.__rc_sync(); }
    append(k, v) { this.__rc_l.push([k, String(v)]); this.__rc_u && this.__rc_u.__rc_sync(); }
    delete(k) { this.__rc_l = this.__rc_l.filter(x => x[0] !== k); this.__rc_u && this.__rc_u.__rc_sync(); }
    sort() { this.__rc_l.sort((a, b) => a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0); }
    forEach(f, t) { for (const [k, v] of this.__rc_l) f.call(t, v, k, this); }
    keys() { return this.__rc_l.map(x => x[0])[Symbol.iterator](); }
    values() { return this.__rc_l.map(x => x[1])[Symbol.iterator](); }
    entries() { return this.__rc_l.map(x => x.slice())[Symbol.iterator](); }
    [Symbol.iterator]() { return this.entries(); }
    get size() { return this.__rc_l.length; }
    toString() { const e = s => encodeURIComponent(s).replace(/%20/g, "+"); return this.__rc_l.map(([k, v]) => e(k) + "=" + e(v)).join("&"); }
  }
  class URL {
    constructor(u, base) {
      const parts = H.urlParse(String(u), base === undefined ? null : String(base instanceof URL ? base.href : base));
      if (!parts) throw new TypeError("Invalid URL: " + u);
      this.__rc_set(parts);
    }
    // [href, protocol, username, password, hostname, port, pathname, search, hash, origin]
    __rc_set(p) { this.__rc_p = p; if (this.__rc_sp && !this.__rc_busy) this.__rc_sp.__rc_l = new URLSearchParams(p[7]).__rc_l; }
    __rc_sync() { this.__rc_busy = true; try { this.search = this.__rc_sp.toString(); } finally { this.__rc_busy = false; } }
    __rc_part(name, v) { this.__rc_set(H.urlSet(this.__rc_p[0], name, String(v))); }
    get href() { return this.__rc_p[0]; } set href(v) { const p = H.urlParse(String(v), null); if (!p) throw new TypeError("Invalid URL"); this.__rc_set(p); }
    get protocol() { return this.__rc_p[1]; } set protocol(v) { this.__rc_part("protocol", v); }
    get username() { return this.__rc_p[2]; } set username(v) { this.__rc_part("username", v); }
    get password() { return this.__rc_p[3]; } set password(v) { this.__rc_part("password", v); }
    get hostname() { return this.__rc_p[4]; } set hostname(v) { this.__rc_part("hostname", v); }
    get port() { return this.__rc_p[5]; } set port(v) { this.__rc_part("port", v); }
    get pathname() { return this.__rc_p[6]; } set pathname(v) { this.__rc_part("pathname", v); }
    get origin() { return this.__rc_p[9]; }
    get host() { return this.__rc_p[4] + (this.__rc_p[5] ? ":" + this.__rc_p[5] : ""); } set host(v) { this.__rc_part("host", v); }
    get search() { return this.__rc_p[7]; } set search(v) { this.__rc_part("search", v); }
    get hash() { return this.__rc_p[8]; } set hash(v) { this.__rc_part("hash", v); }
    get searchParams() { if (!this.__rc_sp) { this.__rc_sp = new URLSearchParams(this.__rc_p[7]); this.__rc_sp.__rc_u = this; } return this.__rc_sp; }
    toString() { return this.__rc_p[0]; } toJSON() { return this.__rc_p[0]; }
    static canParse(u, b) { return !!H.urlParse(String(u), b === undefined ? null : String(b)); }
    static parse(u, b) { try { return new URL(u, b); } catch (e) { return null; } }
    static createObjectURL(b) { const u = "blob:" + (location.origin === "null" ? "null" : location.origin) + "/" + crypto.randomUUID(); BLOB_URLS.set(u, b);
      // The loader gets a copy, for images and the like (media is played from here).
      if (b instanceof Blob && !/^(video|audio)\//.test(b.type)) H.blobAdd(u, b.type, b.__rc_b.length ? b.__rc_b.slice() : new Uint8Array(0));
      return u; }
    static revokeObjectURL(u) { if (BLOB_URLS.has(u)) setTimeout(() => H.blobDrop(String(u)), 10000); /* loads that have begun go on */ BLOB_URLS.delete(String(u)); }
  }
  // UTF-8 for real (lone surrogates become U+FFFD, as the spec says).
  function utf8Encode(str) {
    str = String(str);
    const out = new Uint8Array(str.length * 3);
    let j = 0;
    for (let i = 0; i < str.length; i++) {
      let c = str.charCodeAt(i);
      if (c >= 0xd800 && c <= 0xdbff && i + 1 < str.length) {
        const d = str.charCodeAt(i + 1);
        if (d >= 0xdc00 && d <= 0xdfff) { c = 0x10000 + ((c - 0xd800) << 10) + (d - 0xdc00); i++; }
      }
      if (c >= 0xd800 && c <= 0xdfff) c = 0xfffd;
      if (c < 0x80) out[j++] = c;
      else if (c < 0x800) { out[j++] = 0xc0 | (c >> 6); out[j++] = 0x80 | (c & 63); }
      else if (c < 0x10000) { out[j++] = 0xe0 | (c >> 12); out[j++] = 0x80 | ((c >> 6) & 63); out[j++] = 0x80 | (c & 63); }
      else { out[j++] = 0xf0 | (c >> 18); out[j++] = 0x80 | ((c >> 12) & 63); out[j++] = 0x80 | ((c >> 6) & 63); out[j++] = 0x80 | (c & 63); }
    }
    return out.slice(0, j);
  }
  function utf8Decode(a, fatal) {
    let s = "", i = 0;
    const n = a.length;
    const bad = () => { if (fatal) throw new TypeError("The encoded data was not valid utf-8"); return "�"; };
    const chunk = [];
    const flush = () => { if (chunk.length) { s += String.fromCharCode.apply(null, chunk); chunk.length = 0; } };
    while (i < n) {
      const b = a[i];
      let c = -1, need = 0;
      if (b < 0x80) { c = b; i++; }
      else if (b >= 0xc2 && b < 0xe0) { need = 1; c = b & 31; }
      else if (b >= 0xe0 && b < 0xf0) { need = 2; c = b & 15; }
      else if (b >= 0xf0 && b < 0xf5) { need = 3; c = b & 7; }
      else { i++; flush(); s += bad(); continue; }
      if (need) {
        let k = 1;
        for (; k <= need; k++) { const x = a[i + k]; if (x === undefined || (x & 0xc0) !== 0x80) break; c = (c << 6) | (x & 63); }
        if (k <= need || (need === 2 && (c < 0x800 || (c >= 0xd800 && c <= 0xdfff))) || (need === 3 && (c < 0x10000 || c > 0x10ffff))) { i += Math.max(1, k - (k <= need ? 0 : 0)); flush(); s += bad(); continue; }
        i += need + 1;
      }
      if (c > 0xffff) { c -= 0x10000; chunk.push(0xd800 + (c >> 10), 0xdc00 + (c & 1023)); }
      else chunk.push(c);
      if (chunk.length > 8000) flush();
    }
    flush();
    return s;
  }
  function toBytes(b) {
    if (b === undefined || b === null) return new Uint8Array(0);
    if (b instanceof Uint8Array) return b;
    if (b instanceof ArrayBuffer) return new Uint8Array(b);
    if (ArrayBuffer.isView(b)) return new Uint8Array(b.buffer, b.byteOffset, b.byteLength);
    if (typeof b === "string") return utf8Encode(b);
    if (b instanceof Blob) return b.__rc_b;
    return utf8Encode(String(b));
  }
  const W1252 = "€\u0081‚ƒ„…†‡ˆ‰Š‹Œ\u008dŽ\u008f\u0090‘’“”•–—˜™š›œ\u009džŸ";
  class TextEncoder {
    get encoding() { return "utf-8"; }
    encode(s) { return utf8Encode(s === undefined ? "" : s); }
    encodeInto(s, dest) { const b = utf8Encode(s); const n = Math.min(b.length, dest.length); dest.set(b.subarray(0, n)); return { read: n === b.length ? String(s).length : utf8Decode(b.subarray(0, n)).length, written: n }; }
  }
  class TextDecoder {
    constructor(label, o) {
      const l = String(label === undefined ? "utf-8" : label).trim().toLowerCase();
      const map = { "utf-8": "utf-8", utf8: "utf-8", "unicode-1-1-utf-8": "utf-8", "utf-16le": "utf-16le", "utf-16": "utf-16le", "utf-16be": "utf-16be", latin1: "windows-1252", "iso-8859-1": "windows-1252", ascii: "windows-1252", "us-ascii": "windows-1252", "windows-1252": "windows-1252" };
      if (!map[l]) throw new RangeError(`The encoding label provided ('${label}') is invalid.`);
      this.encoding = map[l]; this.fatal = !!(o && o.fatal); this.ignoreBOM = !!(o && o.ignoreBOM); this.__rc_pending = null;
    }
    decode(b, o) {
      let a = toBytes(b);
      if (this.__rc_pending) { const m = new Uint8Array(this.__rc_pending.length + a.length); m.set(this.__rc_pending); m.set(a, this.__rc_pending.length); a = m; this.__rc_pending = null; }
      if (o && o.stream && this.encoding === "utf-8") {
        // Keep an incomplete trailing sequence for the next call.
        let k = a.length - 1, back = 0;
        while (k >= 0 && back < 3 && (a[k] & 0xc0) === 0x80) { k--; back++; }
        if (k >= 0 && a[k] >= 0xc0) { const need = a[k] >= 0xf0 ? 3 : a[k] >= 0xe0 ? 2 : 1; if (back < need) { this.__rc_pending = a.slice(k); a = a.subarray(0, k); } }
      }
      if (this.encoding === "utf-8") {
        if (!this.ignoreBOM && a[0] === 0xef && a[1] === 0xbb && a[2] === 0xbf) a = a.subarray(3);
        return utf8Decode(a, this.fatal);
      }
      if (this.encoding === "windows-1252") { let s = ""; for (const x of a) s += x >= 0x80 && x < 0xa0 ? W1252[x - 0x80] : String.fromCharCode(x); return s; }
      let s = "";
      const be = this.encoding === "utf-16be";
      for (let i = 0; i + 1 < a.length; i += 2) s += String.fromCharCode(be ? (a[i] << 8) | a[i + 1] : a[i] | (a[i + 1] << 8));
      return !this.ignoreBOM && s.charCodeAt(0) === 0xfeff ? s.slice(1) : s;
    }
  }
  // Blobs hold bytes; object URLs are only resolvable inside this page.
  const BLOB_URLS = new Map();
  class Blob {
    constructor(parts, o) {
      const chunks = (parts || []).map(p => p instanceof Blob ? p.__rc_b : toBytes(p));
      const n = chunks.reduce((x, c) => x + c.length, 0);
      const b = new Uint8Array(n);
      let k = 0;
      for (const c of chunks) { b.set(c, k); k += c.length; }
      this.__rc_b = b; this.type = (o && o.type ? String(o.type) : "").toLowerCase();
    }
    get size() { return this.__rc_b.length; }
    get __rc_s() { return utf8Decode(this.__rc_b); }
    text() { return Promise.resolve(utf8Decode(this.__rc_b)); }
    arrayBuffer() { return Promise.resolve(this.__rc_b.slice().buffer); }
    bytes() { return Promise.resolve(this.__rc_b.slice()); }
    slice(a, b, type) { const x = new Blob([], { type: type || "" }); x.__rc_b = this.__rc_b.slice(a, b); return x; }
    stream() { return streamOf(this.__rc_b); }
  }
  class FileReader extends EventTarget {
    constructor() { super(); this.readyState = 0; this.result = null; this.error = null; for (const e of ["load", "loadend", "loadstart", "error", "abort", "progress"]) this["on" + e] = null; }
    __rc_read(blob, conv) {
      this.readyState = 1;
      setTimeout(() => {
        try { this.result = conv(blob.__rc_b, blob.type); } catch (e) { this.error = e; }
        this.readyState = 2;
        for (const t of this.error ? ["error", "loadend"] : ["load", "loadend"]) { const ev = new ProgressEvent(t, { loaded: blob.size, total: blob.size, lengthComputable: true }); this.dispatchEvent(ev); if (typeof this["on" + t] === "function") this["on" + t](ev); }
      }, 0);
    }
    readAsText(b) { this.__rc_read(b, x => utf8Decode(x)); }
    readAsArrayBuffer(b) { this.__rc_read(b, x => x.slice().buffer); }
    readAsBinaryString(b) { this.__rc_read(b, x => { let s = ""; for (const c of x) s += String.fromCharCode(c); return s; }); }
    readAsDataURL(b) { this.__rc_read(b, (x, t) => { let s = ""; for (const c of x) s += String.fromCharCode(c); return "data:" + (t || "application/octet-stream") + ";base64," + btoa(s); }); }
    abort() { this.readyState = 2; }
  }
  // structuredClone: the types pages actually post (no functions, no DOM).
  function structuredClone(v, seen = new Map()) {
    if (typeof v !== "object" || v === null) {
      if (typeof v === "function" || typeof v === "symbol") throw new DOMException((typeof v === "function" ? "Function" : "The") + " object could not be cloned.", "DataCloneError");
      return v;
    }
    if (seen.has(v)) return seen.get(v);
    let out;
    if (v instanceof Date) out = new Date(v.getTime());
    else if (v instanceof RegExp) out = new RegExp(v.source, v.flags);
    else if (v instanceof ArrayBuffer) out = v.slice(0);
    else if (ArrayBuffer.isView(v)) out = new v.constructor(v);
    else if (v instanceof Blob || v instanceof CryptoKey) out = v;
    else if (v instanceof Map) { out = new Map(); seen.set(v, out); for (const [k, x] of v) out.set(structuredClone(k, seen), structuredClone(x, seen)); return out; }
    else if (v instanceof Set) { out = new Set(); seen.set(v, out); for (const x of v) out.add(structuredClone(x, seen)); return out; }
    else if (v instanceof Error) { out = new v.constructor(v.message); out.name = v.name; }
    else if (v instanceof Node) throw new DOMException((typeof v === "function" ? "Function" : "The") + " object could not be cloned.", "DataCloneError");
    else {
      out = Array.isArray(v) ? [] : {};
      seen.set(v, out);
      for (const k of Object.keys(v)) out[k] = structuredClone(v[k], seen);
      return out;
    }
    seen.set(v, out);
    return out;
  }
  // Asking the user. The question has a number; the answer comes to hookPermit.
  const ASKS = new Map();
  const permit = (...features) => new Promise(done => { const id = ASKS.size ? Math.max(...ASKS.keys()) + 1 : 1; ASKS.set(id, done); H.permit(id, features); });
  H.hookPermit = (id, yes) => { const f = ASKS.get(id); ASKS.delete(id); if (f) f(yes); };
  const refused = why => new DOMException(why || "The request is not allowed by the user agent or the platform in the current context.", "NotAllowedError");
  const PERMISSION_NAMES = ["geolocation", "notifications", "push", "persistent-storage", "camera", "microphone", "clipboard-read", "clipboard-write", "screen-wake-lock", "midi", "xr-spatial-tracking", "storage-access"];
  const permissionState = n => n === "clipboard-write" ? "granted" : n === "push" ? "denied" : ["persistent-storage", "screen-wake-lock", "midi", "storage-access"].includes(n) ? "denied" : H.permission(n === "xr-spatial-tracking" ? "webxr" : n);
  const CLIP_WAIT = [];
  H.hookClipboard = t => { for (const f of CLIP_WAIT.splice(0)) f(t); };
  async function readClipboard() {
    if (!(performance.now() - USER_ACTIVATION.at < 5000) || !await permit("clipboard-read")) throw refused();
    return new Promise(f => { CLIP_WAIT.push(f); if (CLIP_WAIT.length === 1) H.clipRead(); });
  }
  let WATCHES = 0;
  const locate = (ok, fail) => {
    if (typeof ok !== "function") throw new TypeError("Geolocation: Argument 1 is not callable.");
    const no = (code, message) => { if (typeof fail === "function") fail({ code, message, PERMISSION_DENIED: 1, POSITION_UNAVAILABLE: 2, TIMEOUT: 3 }); };
    permit("geolocation").then(yes => {
      if (!yes) return no(1, "User denied geolocation prompt");
      const p = H.place();
      if (!p.length) return no(2, "Unknown error acquiring position");
      const coords = { latitude: p[0], longitude: p[1], accuracy: p[2], altitude: null, altitudeAccuracy: null, heading: null, speed: null };
      ok({ coords, timestamp: Date.now() });
    }).catch(reportError);
  };
  async function getUserMedia(c) {
    const want = [];
    if (c && c.audio) want.push("microphone"); if (c && c.video) want.push("camera");
    if (!want.length) throw new TypeError("audio and/or video is required");
    if (!await permit(...want)) throw refused();
    throw new DOMException("The object can not be found here.", "NotFoundError");
  }
  class Notification extends EventTarget {
    constructor(title, o) {
      if (!arguments.length) throw new TypeError("Notification constructor: At least 1 argument required, but only 0 passed");
      super();
      o = Object(o);
      const v = { title: String(title), body: o.body === undefined ? "" : String(o.body), tag: o.tag === undefined ? "" : String(o.tag), icon: o.icon === undefined ? "" : String(o.icon), data: o.data === undefined ? null : o.data, silent: !!o.silent };
      for (const k of Object.keys(v)) Object.defineProperty(this, k, { value: v[k], enumerable: true });
      this.onclick = this.onshow = this.onerror = this.onclose = null;
      const ok = Notification.permission === "granted";
      if (ok) H.notify(v.title, v.body);
      setTimeout(() => this.dispatchEvent(new Event(ok ? "show" : "error")), 0);
    }
    close() {}
    static get permission() { const s = H.permission("notifications"); return s === "prompt" ? "default" : s; }
    static get maxActions() { return 0; }
    static requestPermission(cb) { return permit("notifications").then(() => { const p = Notification.permission; if (typeof cb === "function") cb(p); return p; }); }
  }
  class ClipboardItem {
    constructor(items) { hidden(this, "__rc_items", { ...items }); }
    get types() { return Object.keys(this.__rc_items); }
    async getType(t) { const v = await this.__rc_items[t]; if (v === undefined) throw new DOMException("The type '" + t + "' was not found", "NotFoundError"); return v instanceof Blob ? v : new Blob([v], { type: t }); }
    static supports(t) { return t === "text/plain"; }
  }
  class File extends Blob { constructor(p, n, o) { if (arguments.length < 2) throw new TypeError("File constructor: At least 2 arguments required, but only " + arguments.length + " passed"); super(p, o); this.name = String(n); this.lastModified = o && o.lastModified !== undefined ? +o.lastModified : Date.now(); this.webkitRelativePath = ""; } }
  class FormData {
    constructor(form, by) {
      hidden(this, "__rc_l", []);
      if (form === undefined) return;
      if (!(form instanceof HTMLFormElement)) throw new TypeError("FormData constructor: Argument 1 does not implement interface HTMLFormElement.");
      for (const e of form.elements) {
        const name = e.getAttribute("name"), t = e.type;
        if (!name || e.localName === "fieldset" || isFieldDisabled(e) || e.closest("datalist")) continue;
        if (e.localName === "button" || /^(submit|reset|button|image)$/.test(t)) { if (e === by) this.append(name, e.value); }
        else if (e.localName === "select") { const o = [...e.options]; for (const x of e.multiple ? o.filter(x => x.selected) : o.slice(e.selectedIndex, e.selectedIndex + 1)) if (!x.disabled) this.append(name, x.value); }
        else if (t === "checkbox" || t === "radio") { if (e.checked) this.append(name, e.hasAttribute("value") ? e.getAttribute("value") : "on"); }
        else if (t === "file") { const f = [...e.files]; if (f.length) for (const x of f) this.append(name, x); else this.append(name, new File([], "", { type: "application/octet-stream" })); }
        else this.append(name, e.value);
      }
      form.dispatchEvent(new FormDataEvent("formdata", { bubbles: true, formData: this }));
    }
    static __rc_item(v, name) { return v instanceof Blob ? v instanceof File && name === undefined ? v : new File([v], name === undefined ? "blob" : name, { type: v.type }) : String(v); }
    append(k, v, name) { this.__rc_l.push([String(k), FormData.__rc_item(v, name)]); }
    get(k) { const e = this.__rc_l.find(x => x[0] === String(k)); return e ? e[1] : null; }
    getAll(k) { return this.__rc_l.filter(x => x[0] === String(k)).map(x => x[1]); }
    has(k) { return this.__rc_l.some(x => x[0] === String(k)); }
    set(k, v, name) {
      k = String(k); const item = [k, FormData.__rc_item(v, name)], i = this.__rc_l.findIndex(x => x[0] === k);
      if (i < 0) this.__rc_l.push(item); else { this.__rc_l[i] = item; for (let j = this.__rc_l.length; --j > i;) if (this.__rc_l[j][0] === k) this.__rc_l.splice(j, 1); }
    }
    delete(k) { for (let j = this.__rc_l.length; j--;) if (this.__rc_l[j][0] === String(k)) this.__rc_l.splice(j, 1); }
    *entries() { for (const [k, v] of this.__rc_l) yield [k, v]; }
    *keys() { for (const [k] of this.__rc_l) yield k; }
    *values() { for (const [, v] of this.__rc_l) yield v; }
    [Symbol.iterator]() { return this.entries(); }
    forEach(f, self) { for (const [k, v] of [...this.__rc_l]) f.call(self, v, k, this); }
  }
  // multipart/form-data: [bytes, boundary]
  function multipart(fd) {
    const mark = "----RaccoonFormBoundary" + crypto.randomUUID().replace(/-/g, ""), out = [];
    const crlf = t => t.replace(/\r\n|\r|\n/g, "\r\n"), quote = t => t.replace(/"/g, "%22").replace(/\r/g, "%0D").replace(/\n/g, "%0A");
    for (const [k, v] of fd.__rc_l) {
      const head = "--" + mark + '\r\nContent-Disposition: form-data; name="' + quote(crlf(k)) + '"';
      if (typeof v === "string") out.push(head + "\r\n\r\n" + crlf(v) + "\r\n");
      else out.push(head + '; filename="' + quote(v.name) + '"\r\nContent-Type: ' + (v.type || "application/octet-stream") + "\r\n\r\n", v, "\r\n");
    }
    out.push("--" + mark + "--\r\n");
    return [new Blob(out).__rc_b, mark];
  }
  const B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  function btoa(s) { s = String(s); let o = ""; for (let i = 0; i < s.length; i += 3) { const a = s.charCodeAt(i), b = s.charCodeAt(i + 1), c = s.charCodeAt(i + 2); if (a > 255 || b > 255 || c > 255) throw new DOMException("String contains an invalid character", "InvalidCharacterError"); const n = (a << 16) | ((b || 0) << 8) | (c || 0); o += B64[(n >> 18) & 63] + B64[(n >> 12) & 63] + (i + 1 < s.length ? B64[(n >> 6) & 63] : "=") + (i + 2 < s.length ? B64[n & 63] : "="); } return o; }
  function atob(s) { s = String(s).replace(/[\s=]/g, ""); let o = ""; let buf = 0, bits = 0; for (const ch of s) { const v = B64.indexOf(ch); if (v < 0) throw new DOMException("String contains an invalid character", "InvalidCharacterError"); buf = (buf << 6) | v; bits += 6; if (bits >= 8) { bits -= 8; o += String.fromCharCode((buf >> bits) & 255); } } return o; }

  class Storage {
    constructor(kind) { this.__rc_k = kind; }
    getItem(k) { return H.storageGet(this.__rc_k, String(k)); }
    setItem(k, v) { if (!H.storageSet(this.__rc_k, String(k), String(v))) throw new DOMException("Storage quota exceeded", "QuotaExceededError"); }
    removeItem(k) { H.storageRemove(this.__rc_k, String(k)); }
    clear() { H.storageClear(this.__rc_k); }
    key(i) { return H.storageKeys(this.__rc_k)[i] || null; }
    get length() { return H.storageKeys(this.__rc_k).length; }
  }
  const storageProxy = kind => new Proxy(new Storage(kind), {
    get(t, k) { if (typeof k !== "string" || k in t) { const v = t[k]; return typeof v === "function" ? v.bind(t) : v; } const v = t.getItem(k); return v === null ? undefined : v; },
    set(t, k, v) { if (typeof k === "string" && !(k in t)) t.setItem(k, v); return true; },
    deleteProperty(t, k) { t.removeItem(k); return true; },
    ownKeys(t) { return H.storageKeys(t.__rc_k); },
    getOwnPropertyDescriptor(t, k) { const v = t.getItem(String(k)); return v === null ? undefined : { value: v, enumerable: true, configurable: true, writable: true }; },
  });

  const location = {
    get href() { return H.url(); }, set href(v) { H.navigate(String(v), false); },
    get __rc_u() { return new URL(H.url()); },
    get protocol() { return this.__rc_u.protocol; }, get host() { return this.__rc_u.host; }, get hostname() { return this.__rc_u.hostname; },
    get port() { return this.__rc_u.port; }, get pathname() { return this.__rc_u.pathname; }, get search() { return this.__rc_u.search; },
    get hash() { return this.__rc_u.hash; }, set hash(v) { const u = this.__rc_u; u.hash = v; H.navigate(u.href, false); },
    set search(v) { const u = this.__rc_u; u.search = v; H.navigate(u.href, false); },
    set protocol(v) { const u = this.__rc_u; u.protocol = v; H.navigate(u.href, false); },
    set host(v) { const u = this.__rc_u; u.host = v; H.navigate(u.href, false); },
    set hostname(v) { const u = this.__rc_u; u.hostname = v; H.navigate(u.href, false); },
    set port(v) { const u = this.__rc_u; u.port = v; H.navigate(u.href, false); },
    set pathname(v) { const u = this.__rc_u; u.pathname = v; H.navigate(u.href, false); },
    get origin() { return this.__rc_u.origin; },
    get ancestorOrigins() { return []; },
    assign(u) { H.navigate(new URL(String(u), H.url()).href, false); },
    replace(u) { H.navigate(new URL(String(u), H.url()).href, true); },
    reload() { H.navigate(H.url(), true); },
    toString() { return H.url(); },
  };
  const history = {
    get length() { return 1; }, state: null, scrollRestoration: "auto",
    pushState(s, _, u) { this.__rc_set(s, u, false); },
    replaceState(s, _, u) { this.__rc_set(s, u, true); },
    __rc_set(s, u, replace) {
      let json; try { json = s === undefined ? undefined : JSON.stringify(s); } catch (e) { throw new DOMException("state is not serializable", "DataCloneError"); }
      const url = u == null ? H.url() : new URL(String(u), H.url()).href;
      if (new URL(url).origin !== new URL(H.url()).origin) throw new DOMException("cannot change origin", "SecurityError");
      this.state = s === undefined ? null : JSON.parse(json);
      H.setUrl(url, json, replace);
    },
    back() { H.historyGo(-1); }, forward() { H.historyGo(1); }, go(n) { H.historyGo(n | 0); },
  };
  // [oscpu, screen w, screen h, cores, memory, languages, privacy level,
  //  engine family, client hint brands, client hint platform, mobile]
  const FP = H.fingerprint();
  const FP_LANGS = Object.freeze(FP[5].split(","));
  // The chosen browser identity (Settings > Browser identity).
  const FAMILY = FP[7], GECKO = FAMILY === "gecko", UA = H.userAgent();
  const navigator = {
    userAgent: UA, appName: "Netscape", appVersion: GECKO ? "5.0 (" + FP[0].split(";")[0] + ")" : UA.replace(/^Mozilla\//, ""), appCodeName: "Mozilla", product: "Gecko",
    productSub: GECKO ? "20100101" : "20030107", vendor: FAMILY === "chromium" ? "Google Inc." : GECKO ? "" : "Apple Computer, Inc.", vendorSub: "",
    platform: H.platform(), oscpu: FP[0], language: FP_LANGS[0], languages: FP_LANGS, onLine: true, cookieEnabled: true, doNotTrack: "1",
    hardwareConcurrency: +FP[3], maxTouchPoints: H.touch() ? 5 : 0, webdriver: false, pdfViewerEnabled: false, deviceMemory: +FP[4],
    globalPrivacyControl: true,
    plugins: [], mimeTypes: [],
    connection: { effectiveType: "4g", downlink: 10, rtt: 50, saveData: false, addEventListener() {} },
    // Answers follow the codecs present and the render-quality limits.
    mediaCapabilities: {
      decodingInfo(cfg) {
        cfg = cfg || {};
        const mse = cfg.type === "media-source";
        const q = (t, extra) => t && t.contentType ? H.mediaSupports(t.contentType + extra, mse) !== "" : true;
        const v = cfg.video, a = cfg.audio;
        if (!v && !a) return Promise.reject(new TypeError("decodingInfo needs audio or video"));
        const vExtra = v ? "; width=" + (v.width | 0) + "; height=" + (v.height | 0) + (v.framerate ? "; framerate=" + v.framerate : "") : "";
        const ok = q(v, vExtra) && q(a, "");
        return Promise.resolve({ supported: ok, smooth: ok, powerEfficient: false, keySystemAccess: null, configuration: cfg });
      },
      encodingInfo(cfg) { return Promise.resolve({ supported: false, smooth: false, powerEfficient: false, configuration: cfg }); },
    },
    serviceWorker: undefined,
    storage: { estimate: () => Promise.resolve({ quota: 0, usage: 0 }), persist: () => Promise.resolve(false) },
    // Beacons (analytics/error reports) are not sent; logged for debugging.
    // A fire-and-forget POST (Beacon API). Analytics hosts are still
    // dropped by the tracker blocker in the network layer.
    sendBeacon(url, data) {
      let abs;
      try { abs = new URL(String(url), DOC.baseURI); } catch (e) { throw new TypeError("sendBeacon: invalid URL"); }
      if (abs.protocol !== "http:" && abs.protocol !== "https:") throw new TypeError("sendBeacon: URL must be http(s)");
      const headers = new Headers();
      const body = bodyText(data === undefined ? null : data, headers);
      const hdrs = []; headers.forEach((v, k) => hdrs.push([k, v]));
      const id = H.fetchStart(abs.href, "POST", hdrs, body === undefined ? undefined : toBytes(body), "no-cors", "include", "");
      if (id >= 0) FETCHES.set(id, () => {});
      return id >= 0;
    },
    javaEnabled() { return false; },
    vibrate() { return false; },
    share: undefined,
    userAgentData: undefined,
    getGamepads() { return []; },
  };
  // With "Ultra" privacy every page sees the same common screen.
  const FAKE_SCREEN = +FP[1] > 0 ? [+FP[1], +FP[2]] : null;
  const screen = {
    get width() { return FAKE_SCREEN ? FAKE_SCREEN[0] : G.innerWidth; }, get height() { return FAKE_SCREEN ? FAKE_SCREEN[1] : G.innerHeight; },
    get availWidth() { return FAKE_SCREEN ? FAKE_SCREEN[0] : G.innerWidth; }, get availHeight() { return FAKE_SCREEN ? FAKE_SCREEN[1] - 40 : G.innerHeight; },
    availLeft: 0, availTop: 0, colorDepth: 24, pixelDepth: 24, isExtended: false,
    orientation: { get type() { return screen.width >= screen.height ? "landscape-primary" : "portrait-primary"; }, angle: 0, addEventListener() {}, removeEventListener() {} },
    addEventListener() {}, removeEventListener() {},
  };
  // Performance, as in Firefox: everything lives on the prototypes; the
  // object keeps real marks, measures and a navigation entry.
  const TIME_ORIGIN = Math.round(Date.now() - H.now());
  const PERF_ENTRIES = [];
  const PERF_ENTRY = new WeakMap();
  const PERF_TIMES = { domInteractive: 0, domContentLoadedEventStart: 0, domContentLoadedEventEnd: 0, domComplete: 0, loadEventStart: 0, loadEventEnd: 0 };
  const illegal = () => { throw new TypeError("Illegal constructor."); };
  class PerformanceEntry {
    constructor() { illegal(); }
    get name() { return PERF_ENTRY.get(this).name; }
    get entryType() { return PERF_ENTRY.get(this).entryType; }
    get startTime() { return PERF_ENTRY.get(this).startTime; }
    get duration() { return PERF_ENTRY.get(this).duration; }
    toJSON() { return { name: this.name, entryType: this.entryType, startTime: this.startTime, duration: this.duration }; }
  }
  class PerformanceMark extends PerformanceEntry {
    constructor(name, options) {
      if (arguments.length < 1) throw new TypeError("PerformanceMark constructor: At least 1 argument required, but only 0 passed");
      const o = Object.create(new.target.prototype);
      PERF_ENTRY.set(o, { name: String(name), entryType: "mark", startTime: options && options.startTime !== undefined ? +options.startTime : H.now(), duration: 0, detail: options && options.detail !== undefined ? options.detail : null });
      return o;
    }
    get detail() { return PERF_ENTRY.get(this).detail; }
  }
  class PerformanceMeasure extends PerformanceEntry { get detail() { return PERF_ENTRY.get(this).detail; } }
  class PerformanceNavigationTiming extends PerformanceEntry {}
  {
    const timingField = k => function () { return PERF_TIMES[k]; };
    for (const k of Object.keys(PERF_TIMES))
      Object.defineProperty(PerformanceNavigationTiming.prototype, k, { get: timingField(k), enumerable: true, configurable: true });
    const zero = () => 0;
    for (const k of ["unloadEventStart", "unloadEventEnd", "redirectCount", "workerStart", "redirectStart", "redirectEnd", "fetchStart",
      "domainLookupStart", "domainLookupEnd", "connectStart", "connectEnd", "secureConnectionStart", "requestStart", "responseStart",
      "responseEnd", "transferSize", "encodedBodySize", "decodedBodySize"])
      Object.defineProperty(PerformanceNavigationTiming.prototype, k, { get: zero, enumerable: true, configurable: true });
    Object.defineProperty(PerformanceNavigationTiming.prototype, "type", { get() { return "navigate"; }, enumerable: true, configurable: true });
    Object.defineProperty(PerformanceNavigationTiming.prototype, "initiatorType", { get() { return "navigation"; }, enumerable: true, configurable: true });
    Object.defineProperty(PerformanceNavigationTiming.prototype, "nextHopProtocol", { get() { return "h2"; }, enumerable: true, configurable: true });
    for (const C of [PerformanceEntry, PerformanceMark, PerformanceMeasure, PerformanceNavigationTiming])
      for (const k of Object.getOwnPropertyNames(C.prototype))
        if (k !== "constructor") { const d = Object.getOwnPropertyDescriptor(C.prototype, k); d.enumerable = true; Object.defineProperty(C.prototype, k, d); }
  }
  function perfEntry(C, data) { const o = Object.create(C.prototype); PERF_ENTRY.set(o, data); return o; }
  const NAV_ENTRY = perfEntry(PerformanceNavigationTiming, { name: "", entryType: "navigation", startTime: 0, duration: 0 });
  class PerformanceTiming { constructor() { illegal(); } toJSON() { const o = {}; for (const k in PerformanceTiming.prototype) if (k !== "toJSON") o[k] = this[k]; return o; } }
  for (const k of ["navigationStart", "unloadEventStart", "unloadEventEnd", "redirectStart", "redirectEnd", "fetchStart", "domainLookupStart",
    "domainLookupEnd", "connectStart", "connectEnd", "secureConnectionStart", "requestStart", "responseStart", "responseEnd", "domLoading",
    "domInteractive", "domContentLoadedEventStart", "domContentLoadedEventEnd", "domComplete", "loadEventStart", "loadEventEnd"]) {
    Object.defineProperty(PerformanceTiming.prototype, k, {
      get() {
        if (k in PERF_TIMES) return PERF_TIMES[k] ? TIME_ORIGIN + PERF_TIMES[k] : 0;
        if (/^(unload|redirect|secureConnection)/.test(k)) return 0;
        return TIME_ORIGIN;
      }, enumerable: true, configurable: true,
    });
  }
  class PerformanceNavigation { constructor() { illegal(); } get type() { return 0; } get redirectCount() { return 0; } toJSON() { return { type: 0, redirectCount: 0 }; } }
  for (const k of ["type", "redirectCount"]) { const d = Object.getOwnPropertyDescriptor(PerformanceNavigation.prototype, k); d.enumerable = true; Object.defineProperty(PerformanceNavigation.prototype, k, d); }
  Object.assign(PerformanceNavigation, { TYPE_NAVIGATE: 0, TYPE_RELOAD: 1, TYPE_BACK_FORWARD: 2, TYPE_RESERVED: 255 });
  const PERF_TIMING = Object.create(PerformanceTiming.prototype), PERF_NAVIGATION = Object.create(PerformanceNavigation.prototype);
  class EventCounts { constructor() { illegal(); } get size() { return 0; } get(k) { return undefined; } has() { return false; } forEach() {} keys() { return [][Symbol.iterator](); } values() { return [][Symbol.iterator](); } entries() { return [][Symbol.iterator](); } [Symbol.iterator]() { return [][Symbol.iterator](); } }
  const EVENT_COUNTS = Object.create(EventCounts.prototype);
  function perfFind(name, type) {
    const nav = PERF_ENTRY.get(NAV_ENTRY);
    if (!nav.name) nav.name = G.location.href;
    const all = [NAV_ENTRY, ...PERF_ENTRIES];
    return all.filter(e => (name === undefined || e.name === name) && (type === undefined || e.entryType === type));
  }
  class Performance extends EventTarget {
    constructor() { illegal(); }
    now() { return H.now(); }
    get timeOrigin() { return TIME_ORIGIN; }
    get timing() { return PERF_TIMING; }
    get navigation() { return PERF_NAVIGATION; }
    get eventCounts() { return EVENT_COUNTS; }
    get interactionCount() { return 0; }
    get onresourcetimingbufferfull() { return null; } set onresourcetimingbufferfull(v) {}
    mark(name, options) {
      if (arguments.length < 1) throw new TypeError("Performance.mark: At least 1 argument required, but only 0 passed");
      const m = new PerformanceMark(name, options);
      PERF_ENTRIES.push(m);
      perfNew(m);
      return m;
    }
    measure(name, start, end) {
      if (arguments.length < 1) throw new TypeError("Performance.measure: At least 1 argument required, but only 0 passed");
      const at = v => {
        if (v === undefined) return undefined;
        if (typeof v === "number") return v;
        const m = perfFind(String(v), "mark").pop();
        if (!m) {
          const t = PERF_TIMING.toJSON()[v];
          if (typeof t === "number") return Math.max(0, t - PERF_TIMING.navigationStart);
          throw new DOMException("Performance.measure: Given mark name, " + v + ", is unknown", "SyntaxError");
        }
        return m.startTime;
      };
      let detail = null, s, e;
      if (start && typeof start === "object") { detail = start.detail === undefined ? null : start.detail; s = at(start.start); e = at(start.end); if (e === undefined && start.duration !== undefined) e = (s || 0) + +start.duration; }
      else { s = at(start); e = at(end); }
      if (s === undefined) s = 0;
      if (e === undefined) e = H.now();
      const m = perfEntry(PerformanceMeasure, { name: String(name), entryType: "measure", startTime: s, duration: e - s, detail });
      PERF_ENTRIES.push(m);
      perfNew(m);
      return m;
    }
    clearMarks(name) { for (let i = PERF_ENTRIES.length; i--;) if (PERF_ENTRIES[i].entryType === "mark" && (name === undefined || PERF_ENTRIES[i].name === String(name))) PERF_ENTRIES.splice(i, 1); }
    clearMeasures(name) { for (let i = PERF_ENTRIES.length; i--;) if (PERF_ENTRIES[i].entryType === "measure" && (name === undefined || PERF_ENTRIES[i].name === String(name))) PERF_ENTRIES.splice(i, 1); }
    clearResourceTimings() {}
    setResourceTimingBufferSize() {}
    getEntries() { return perfFind(); }
    getEntriesByType(type) { if (arguments.length < 1) throw new TypeError("Performance.getEntriesByType: At least 1 argument required, but only 0 passed"); return perfFind(undefined, String(type)); }
    getEntriesByName(name, type) { if (arguments.length < 1) throw new TypeError("Performance.getEntriesByName: At least 1 argument required, but only 0 passed"); return perfFind(String(name), type === undefined ? undefined : String(type)); }
    toJSON() { return { timeOrigin: this.timeOrigin, timing: this.timing.toJSON(), navigation: this.navigation.toJSON(), eventCounts: {} }; }
  }
  for (const k of Object.getOwnPropertyNames(Performance.prototype))
    if (k !== "constructor") { const d = Object.getOwnPropertyDescriptor(Performance.prototype, k); d.enumerable = true; Object.defineProperty(Performance.prototype, k, d); }
  const performance = Object.create(Performance.prototype);
  const CSS = {
    supports: (p, v) => H.cssSupports(v === undefined ? String(p) : "(" + p + ": " + v + ")"),
    escape: s => String(s).replace(/([^\w-]|^-?\d)/g, (m, c, i) => /\d/.test(c) && !/[^\w-]/.test(c) ? "\\3" + c + " " : "\\" + c),
  };
  // Live MediaQueryLists (weakly held) and their last result, so "change"
  // fires when the viewport or the preferred colour scheme changes.
  const MQLS = [];
  function matchMedia(q) {
    const mql = new EventTarget();
    Object.defineProperty(mql, "matches", { get: () => H.mediaMatches(String(q)) });
    mql.media = String(q); mql.onchange = null;
    mql.addListener = cb => mql.addEventListener("change", cb);
    mql.removeListener = cb => mql.removeEventListener("change", cb);
    MQLS.push({ ref: typeof WeakRef === "function" ? new WeakRef(mql) : { deref: () => mql }, last: mql.matches });
    return mql;
  }
  function mediaRecheck() {
    for (let i = MQLS.length - 1; i >= 0; i--) {
      const e = MQLS[i], m = e.ref.deref();
      if (!m) { MQLS.splice(i, 1); continue; }
      const now = m.matches;
      if (now === e.last) continue;
      e.last = now;
      let ev;
      try { ev = new Event("change"); Object.defineProperty(ev, "matches", { value: now }); Object.defineProperty(ev, "media", { value: m.media }); } catch (_) { continue; }
      try { if (typeof m.onchange === "function") m.onchange.call(m, ev); } catch (err) { reportError(err); }
      m.dispatchEvent(ev);
    }
  }
  function getComputedStyle(el, pseudo) {
    const id = idOf(el);
    const ask = p => { p = String(p); const n = p.startsWith("--") ? p : propOf(p.toLowerCase()); return n ? H.computed(id, n) : ""; };
    const readOnly = () => { throw new DOMException("The style is computed and cannot be changed", "NoModificationAllowedError"); };
    propOf("all");
    const own = { getPropertyValue: ask, getPropertyPriority: () => "", item: i => LONGHANDS[i] || "", setProperty: readOnly, removeProperty: readOnly };
    return new Proxy(new CSSStyleDeclaration(null), {
      get(t, k) {
        if (typeof k !== "string") return t[k];
        if (Object.hasOwn(own, k)) return own[k];
        const p = propOf(k);
        if (p) return H.computed(id, p);
        if (k === "length") return LONGHANDS.length;
        if (k === "cssText") return "";
        return isIndex(k) ? LONGHANDS[k] : t[k];
      },
      set(t, k) { if (typeof k === "string" && propOf(k)) readOnly(); return true; },
      has(t, k) { return k in t || typeof k === "string" && (propOf(k) !== null || isIndex(k) && +k < LONGHANDS.length); },
    });
  }
  // crypto.subtle; the work is done by js/crypto.js, loaded on first use.
  const KEYS = new WeakMap();
  class CryptoKey {
    constructor() { illegal(); }
    get type() { return KEYS.get(this).type; }
    get extractable() { return KEYS.get(this).extractable; }
    get algorithm() { return KEYS.get(this).algorithm; }
    get usages() { return KEYS.get(this).usages; }
  }
  class SubtleCrypto { constructor() { illegal(); } }
  let SUBTLE = null;
  const loadSubtle = () => SUBTLE || (SUBTLE = new Function("H", "P", H.cryptoScript())(H, {
    DOMException, KEYS, toBytes, atob: G.atob, btoa: G.btoa,
    newKey: k => { const o = Object.create(CryptoKey.prototype); KEYS.set(o, k); return o; },
  }));
  for (const [n, len] of Object.entries({ encrypt: 3, decrypt: 3, sign: 3, verify: 4, digest: 2, generateKey: 3, deriveKey: 5, deriveBits: 2, importKey: 5, exportKey: 2, wrapKey: 4, unwrapKey: 7 })) {
    const f = { [n](...a) {
      if (a.length < len) return Promise.reject(new TypeError("SubtleCrypto." + n + ": At least " + len + " arguments required, but only " + a.length + " passed"));
      try { return Promise.resolve(loadSubtle()[n](...a)); } catch (e) { return Promise.reject(e); }
    } }[n];
    Object.defineProperty(f, "length", { value: len, configurable: true });
    Object.defineProperty(SubtleCrypto.prototype, n, { value: f, writable: true, enumerable: true, configurable: true });
  }
  const crypto = {
    getRandomValues(a) {
      if (!ArrayBuffer.isView(a) || a instanceof Float32Array || a instanceof Float64Array) throw new DOMException("not an integer array", "TypeMismatchError");
      if (a.byteLength > 65536) throw new DOMException("too many bytes requested", "QuotaExceededError");
      const b = H.randomBytes(a.byteLength); new Uint8Array(a.buffer, a.byteOffset, a.byteLength).set(b); return a;
    },
    randomUUID() { const h = [...crypto.getRandomValues(new Uint8Array(16))].map(b => b.toString(16).padStart(2, "0")); h[6] = "4" + h[6][1]; h[8] = ((parseInt(h[8], 16) & 0x3f) | 0x80).toString(16); return h.slice(0, 4).join("") + "-" + h.slice(4, 6).join("") + "-" + h.slice(6, 8).join("") + "-" + h.slice(8, 10).join("") + "-" + h.slice(10).join(""); },
    subtle: Object.create(SubtleCrypto.prototype),
  };
  // How the console shows a value (Firefox-like, kept short).
  const devFmt = (v, depth, quote) => {
    const t = typeof v;
    if (v === null) return "null";
    if (t === "undefined") return "undefined";
    if (t === "string") return quote ? JSON.stringify(v.length > 2000 ? v.slice(0, 2000) + "…" : v) : v;
    if (t === "bigint") return String(v) + "n";
    if (t === "number" || t === "boolean") return Object.is(v, -0) ? "-0" : String(v);
    if (t === "symbol") return v.toString();
    try {
      if (t === "function") return (/^class\b/.test(Function.prototype.toString.call(v)) ? "class " : "function ") + (v.name || "") + "()";
      if (v instanceof Error) return String(v) + (depth === 0 && v.stack ? "\n" + v.stack : "");
      if (typeof v.nodeType === "number" && typeof v.nodeName === "string") {
        if (v.nodeType === 1) {
          let o = "<" + v.localName;
          if (v.id) o += ' id="' + v.id + '"';
          const c = v.getAttribute && v.getAttribute("class");
          if (c) o += ' class="' + c + '"';
          return o + ">";
        }
        if (v.nodeType === 3) return "#text " + JSON.stringify(String(v.data).slice(0, 200));
        if (v.nodeType === 9) return "HTMLDocument " + (G.location ? G.location.href : "");
        return v.nodeName;
      }
      if (v === G) return "Window " + (G.location ? G.location.href : "");
      const name = (v.constructor && v.constructor.name) || "Object";
      if (Array.isArray(v) || ArrayBuffer.isView(v)) {
        const n = v.length;
        if (depth > 1) return name + "(" + n + ")";
        const items = [];
        for (let i = 0; i < Math.min(n, 100); i++) items.push(devFmt(v[i], depth + 1, true));
        return name + "(" + n + ") [ " + items.join(", ") + (n > 100 ? ", …" : "") + " ]";
      }
      if (v instanceof Map || v instanceof Set) {
        if (depth > 1) return name + "(" + v.size + ")";
        const items = [];
        for (const e of v) { if (items.length >= 50) { items.push("…"); break; } items.push(v instanceof Map ? devFmt(e[0], depth + 1, true) + " → " + devFmt(e[1], depth + 1, true) : devFmt(e, depth + 1, true)); }
        return name + "(" + v.size + ") { " + items.join(", ") + " }";
      }
      if (v instanceof Promise) return "Promise { … }";
      if (v instanceof Date) return "Date " + (isNaN(v) ? "Invalid Date" : v.toISOString());
      if (v instanceof RegExp) return String(v);
      if (depth > 1) return (name === "Object" ? "" : name + " ") + "{…}";
      const keys = Object.keys(v);
      const parts = keys.slice(0, 40).map(k => (/^[A-Za-z_$][\w$]*$/.test(k) ? k : JSON.stringify(k)) + ": " + devFmt(v[k], depth + 1, true));
      return (name === "Object" ? "" : name + " ") + "{ " + parts.join(", ") + (keys.length > 40 ? ", …" : "") + " }";
    } catch (e) {
      return Object.prototype.toString.call(v);
    }
  };
  // printf-style substitution (%s %d %i %f %o %O %c) on a leading string.
  const devArgs = (a) => {
    const out = [];
    let i = 0;
    if (typeof a[0] === "string" && a[0].includes("%")) {
      i = 1;
      out.push(a[0].replace(/%[sdifoOc%]/g, (m) => {
        if (m === "%%") return "%";
        if (i >= a.length) return m;
        const x = a[i++];
        switch (m) {
          case "%c": return "";
          case "%s": return typeof x === "string" ? x : devFmt(x, 1, false);
          case "%d": case "%i": return typeof x === "symbol" ? "NaN" : String(parseInt(x, 10));
          case "%f": return typeof x === "symbol" ? "NaN" : String(parseFloat(x));
          default: return devFmt(x, 1, true);
        }
      }));
    }
    for (; i < a.length; i++) out.push(typeof a[i] === "string" ? a[i] : devFmt(a[i], 0, true));
    return out.join(" ");
  };
  H.hookDevEval = function (code) {
    let v;
    try {
      v = (0, eval_)(code);
    } catch (e) {
      // Frames of the console's own eval are noise.
      const st = e instanceof Error && e.stack ? String(e.stack).split("\n").filter(l => l.trim() && !/eval_script|> eval/.test(l)).join("\n") : "";
      return [false, "Uncaught " + (e instanceof Error ? String(e) + (st ? "\n" + st : "") : devFmt(e, 1, true))];
    }
    return [true, devFmt(v, 0, true)];
  };
  const consoleImpl = {};
  const counts = new Map(), timers = new Map();
  for (const [name, level] of [["log", 0], ["info", 0], ["debug", 0], ["trace", 0], ["warn", 1], ["error", 2], ["assert", 2], ["table", 0], ["dir", 0], ["dirxml", 0], ["group", 0], ["groupCollapsed", 0]]) {
    consoleImpl[name] = function (...a) {
      if (name === "assert") { if (a[0]) return; a = a.slice(1); a.unshift("Assertion failed:"); }
      if ((name === "group" || name === "groupCollapsed") && !a.length) return;
      H.log(level, devArgs(a));
    };
  }
  consoleImpl.groupEnd = consoleImpl.clear = function () {};
  consoleImpl.count = function (label = "default") { const n = (counts.get(label) || 0) + 1; counts.set(label, n); H.log(0, label + ": " + n); };
  consoleImpl.countReset = function (label = "default") { counts.delete(label); };
  consoleImpl.time = function (label = "default") { timers.set(String(label), G.performance ? G.performance.now() : Date.now()); };
  const timeMsg = (label, end) => {
    label = String(label);
    if (!timers.has(label)) return;
    const ms = (G.performance ? G.performance.now() : Date.now()) - timers.get(label);
    if (end) timers.delete(label);
    H.log(0, label + ": " + ms.toFixed(0) + " ms" + (end ? " - timer ended" : ""));
  };
  consoleImpl.timeLog = function (label = "default") { timeMsg(label, false); };
  consoleImpl.timeEnd = function (label = "default") { timeMsg(label, true); };
  class Audio extends HTMLAudioElement { constructor(src) { const a = DOC.createElement("audio"); a.preload = "auto"; if (src !== undefined) a.src = src; return a; } }
  class Image extends HTMLImageElement { constructor(w, h) { const i = DOC.createElement("img"); if (w) i.width = w; if (h) i.height = h; return i; } }
  class Option extends HTMLOptionElement { constructor(t, v) { const o = DOC.createElement("option"); if (t) o.textContent = t; if (v !== undefined) o.value = v; return o; } }
  // Windows of one origin; what arrives comes like a message to a port.
  class BroadcastChannel extends EventTarget {
    constructor(name) {
      if (!arguments.length) throw new TypeError("BroadcastChannel constructor: At least 1 argument required, but only 0 passed");
      super(); Object.defineProperty(this, "name", { value: String(name), enumerable: true, configurable: true });
      this.onmessage = null; this.onmessageerror = null;
      const id = H.channelOpen(this.name); hidden(this, "__rc_bc", id); PORTS.set(id, this);
    }
    postMessage(message) {
      if (!arguments.length) throw new TypeError("BroadcastChannel.postMessage: At least 1 argument required, but only 0 passed");
      if (!this.__rc_bc) throw new DOMException("BroadcastChannel is closed", "InvalidStateError");
      const p = packMessage(message); H.channelPost(this.__rc_bc, p.json, p.buffers);
    }
    close() { if (!this.__rc_bc) return; H.channelClose(this.__rc_bc); PORTS.delete(this.__rc_bc); hidden(this, "__rc_bc", 0); }
  }
  // Other windows. Each document runs in a sandbox of its own, so all a page
  // ever holds of another window (a frame's, its parent's) is a stand-in
  // that can send messages and navigate; anything else is refused, as it is
  // between origins in every browser.
  const [SELF_WIN, PARENT_WIN, TOP_WIN] = H.winSelf();
  const WINS = new Map();
  const noAccess = k => { throw new DOMException("Permission denied to access property " + JSON.stringify(String(k)) + " on cross-origin object", "SecurityError"); };
  const winKids = id => { const l = H.winChildren(id), out = []; for (let i = 0; i < l.length; i += 2) out.push([l[i], +l[i + 1]]); return out; };
  const childOf = (id, k) => {
    if (typeof k !== "string") return undefined;
    const kids = winKids(id), c = /^\d+$/.test(k) ? kids[+k] : k ? kids.find(e => e[0] === k) : undefined;
    return c ? windowOf(c[1]) : undefined;
  };
  const targetOrigin = o => {
    o = String(o);
    if (o === "*") return o;
    if (o === "/") return H.winOrigin();
    try { return new URL(o).origin; } catch (e) { throw new DOMException("Invalid target origin '" + o + "' in a call to 'postMessage'", "SyntaxError"); }
  };
  // postMessage(message, options), postMessage(message, target, transfer)
  const postArgs = (n, target, transfer) => {
    if (!n) throw new TypeError("Window.postMessage: At least 1 argument required, but only 0 passed");
    if (target !== null && typeof target === "object") { transfer = target.transfer; target = target.targetOrigin; }
    return [target === undefined ? "/" : target, transfer ? [...transfer] : []];
  };
  function windowOf(id) {
    if (!id) return null;
    if (id === SELF_WIN) return G;
    let w = WINS.get(id);
    if (w) return w;
    const go = (url, replace) => H.winGo(id, String(url), !!replace);
    const locMembers = { assign(u) { go(u); }, replace(u) { go(u, true); } };
    const guard = (members, set) => new Proxy({}, {
      get(_, k) { const m = Object.prototype.hasOwnProperty.call(members, k) ? Object.getOwnPropertyDescriptor(members, k) : null; if (m) return m.get ? m.get() : m.value;
        const c = members === locMembers ? undefined : childOf(id, k); if (c) return c;
        if (k === "then" || k === Symbol.toStringTag || k === Symbol.hasInstance || k === Symbol.isConcatSpreadable) return undefined; return noAccess(k); },
      set(_, k, v) { if (k in set) { set[k](v); return true; } return noAccess(k); },
      has(_, k) { if (k in members || childOf(id, k)) return true; if (k === "then" || typeof k === "symbol") return false; return noAccess(k); },
      ownKeys: () => [], getPrototypeOf: () => null, setPrototypeOf: (_, v) => v === null,
      deleteProperty: (_, k) => noAccess(k), defineProperty: (_, k) => noAccess(k),
      getOwnPropertyDescriptor(_, k) { return k in members ? { value: undefined, configurable: true, writable: false, enumerable: false } : k === "then" || typeof k === "symbol" ? undefined : noAccess(k); },
    });
    const loc = guard(locMembers, { href: v => go(v) });
    const members = {
      postMessage(message, target, transfer) {
        const [o, t] = postArgs(arguments.length, target, transfer);
        const to = targetOrigin(o), p = packMessage(message, t);
        H.winPost(id, to, p.json, p.buffers, p.ports);
      },
      focus() {}, blur() {}, close() {},
      get window() { return w; }, get self() { return w; }, get frames() { return w; }, get location() { return loc; },
      get parent() { return windowOf(H.winParent(id)) || w; }, get top() { return windowOf(TOP_WIN); },
      get opener() { return null; }, get closed() { return !H.winOpen(id); }, get length() { return winKids(id).length; },
    };
    w = guard(members, { location: v => go(v) });
    WINS.set(id, w);
    return w;
  }
  // Structured clones between windows: plain JSON with the types JSON lacks
  // as tagged arrays, and binary data beside it.
  const cloneError = what => { throw new DOMException(what + " could not be cloned.", "DataCloneError"); };
  const VIEWS = { Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array, DataView };
  const ERRORS = { Error, EvalError, RangeError, ReferenceError, SyntaxError, TypeError, URIError };
  function packMessage(value, transfer = []) {
    const buffers = [], ports = [], seen = new Map();
    for (const t of transfer) {
      if (t instanceof MessagePort) { if (t.__rc_gone || ports.includes(t)) cloneError("A message port that was already transferred"); ports.push(t); }
      else if (!(t instanceof ArrayBuffer) && !(t instanceof ImageBitmap)) cloneError("The transferred object");
    }
    const bytes = b => { buffers.push(b); return buffers.length - 1; };
    const enc = v => {
      switch (typeof v) {
        case "string": case "boolean": return v;
        case "number": return Number.isFinite(v) && !Object.is(v, -0) ? v : ["n", Object.is(v, -0) ? "-0" : String(v)];
        case "undefined": return ["u"];
        case "bigint": return ["i", String(v)];
        case "function": return cloneError("Function object");
        case "symbol": return cloneError("Symbol");
      }
      if (v === null) return null;
      if (seen.has(v)) return ["x", seen.get(v)];
      seen.set(v, seen.size);
      if (Array.isArray(v)) { const a = new Array(v.length); for (let i = 0; i < v.length; i++) a[i] = i in v ? enc(v[i]) : ["h"]; return ["a", a]; }
      const pr = Object.getPrototypeOf(v);
      if (pr !== Object.prototype && pr !== null) {
        if (v instanceof MessagePort) { const i = ports.indexOf(v); if (i < 0) cloneError("A message port that is not in the transfer list"); return ["p", i]; }
        if (v instanceof Date) return ["d", v.getTime()];
        if (v instanceof RegExp) return ["r", v.source, v.flags];
        if (v instanceof ArrayBuffer) return ["b", bytes(new Uint8Array(v))];
        if (ArrayBuffer.isView(v)) return ["t", v instanceof DataView ? "DataView" : v[Symbol.toStringTag], enc(v.buffer), v.byteOffset, v instanceof DataView ? v.byteLength : v.length];
        if (v instanceof Map) { const l = []; for (const [k, x] of v) l.push(enc(k), enc(x)); return ["m", l]; }
        if (v instanceof Set) return ["e", [...v].map(enc)];
        if (v instanceof Blob) return ["B", v.type, bytes(v.__rc_b), v instanceof File ? v.name : null];
        if (v instanceof ImageData) return ["I", v.width, v.height, bytes(new Uint8Array(v.data.buffer, v.data.byteOffset, v.data.byteLength))];
        if (v instanceof Error) return ["E", ERRORS[v.name] ? v.name : "Error", String(v.message), String(v.stack || "")];
        if (v instanceof Boolean || v instanceof Number || v instanceof String) return ["w", enc(v.valueOf())];
        if (v instanceof EventTarget || v instanceof Event || v instanceof Promise || v instanceof WeakMap || v instanceof WeakSet) cloneError((v[Symbol.toStringTag] || "The") + " object");
      }
      const l = [];
      for (const k of Object.keys(v)) l.push(k, enc(v[k]));
      return ["o", l];
    };
    const json = JSON.stringify(enc(value));
    // Copy what is about to be detached, then move the ports.
    const out = buffers.map(b => transfer.length ? b.slice() : b);
    for (const t of transfer) if (t instanceof ArrayBuffer && t.transfer) t.transfer();
    return { json, buffers: out, ports: ports.map(movePort) };
  }
  function unpackMessage(json, buffers, ports) {
    const got = ports.map(heldPort), objs = [];
    const keep = o => { objs.push(o); return o; };
    const dec = v => {
      if (!Array.isArray(v)) return v;
      switch (v[0]) {
        case "u": case "h": return undefined;
        case "n": return v[1] === "-0" ? -0 : Number(v[1]);
        case "i": return BigInt(v[1]);
        case "x": return objs[v[1]];
        case "a": { const o = keep(new Array(v[1].length)); v[1].forEach((x, i) => { if (!(Array.isArray(x) && x[0] === "h")) o[i] = dec(x); }); return o; }
        case "o": { const o = keep({}); for (let i = 0; i < v[1].length; i += 2) Object.defineProperty(o, v[1][i], { value: dec(v[1][i + 1]), writable: true, enumerable: true, configurable: true }); return o; }
        case "d": return keep(new Date(v[1]));
        case "r": return keep(new RegExp(v[1], v[2]));
        case "b": return keep(buffers[v[1]]);
        case "t": { const at = objs.length; objs.push(null); return objs[at] = new VIEWS[v[1]](dec(v[2]), v[3], v[4]); }
        case "m": { const o = keep(new Map()); for (let i = 0; i < v[1].length; i += 2) o.set(dec(v[1][i]), dec(v[1][i + 1])); return o; }
        case "e": { const o = keep(new Set()); for (const x of v[1]) o.add(dec(x)); return o; }
        case "B": return keep(v[3] === null ? new Blob([buffers[v[2]]], { type: v[1] }) : new File([buffers[v[2]]], v[3], { type: v[1] }));
        case "I": return keep(new ImageData(new Uint8ClampedArray(buffers[v[3]]), v[1], v[2]));
        case "E": { const e = keep(new ERRORS[v[1]](v[2])); try { Object.defineProperty(e, "stack", { value: v[3], writable: true, configurable: true }); } catch (x) {} return e; }
        case "w": return keep(Object(dec(v[1])));
        case "p": return keep(got[v[1]]);
      }
    };
    return { data: dec(JSON.parse(json)), ports: got };
  }
  const messageEvent = (data, ports, origin, source, type = "message") => { const ev = new MessageEvent(type, { data, ports, origin, source }); ev.__rc_trusted = true; return ev; };
  // Message ports. A pair made here stays here (`__rc_other`); once one of
  // them is sent to another window both get a number to reach each other.
  const PORTS = new Map();
  class MessagePort extends EventTarget {
    constructor(key) {
      super();
      if (key !== PORTS) illegal();
      hidden(this, "__rc_other", null); hidden(this, "__rc_gid", 0); hidden(this, "__rc_queue", []); hidden(this, "__rc_on", false);
      hidden(this, "__rc_gone", false); hidden(this, "__rc_handler", null);
    }
    postMessage(message, transfer) {
      if (!arguments.length) throw new TypeError("MessagePort.postMessage: At least 1 argument required, but only 0 passed");
      const t = transfer ? [...(transfer[Symbol.iterator] ? transfer : transfer.transfer || [])] : [];
      if (t.includes(this)) cloneError("The port the message is sent through");
      if (this.__rc_gone) return;
      if (this.__rc_gid) { const p = packMessage(message, t); H.portPost(this.__rc_gid, p.json, p.buffers, p.ports); return; }
      const o = this.__rc_other;
      if (!o) return;
      if ((typeof message !== "object" && typeof message !== "function") || message === null) return portArrived(o, { data: message, ports: [] });
      const p = packMessage(message, t);
      portArrived(o, p);
    }
    start() { if (this.__rc_on) return; this.__rc_on = true; const q = this.__rc_queue.splice(0); for (const m of q) portDeliver(this, m); }
    close() { const o = this.__rc_other; if (this.__rc_gid) { H.portClose(this.__rc_gid); PORTS.delete(this.__rc_gid); } this.__rc_other = null; this.__rc_gone = true; if (o) o.__rc_other = null; }
    get onmessage() { return this.__rc_handler; }
    set onmessage(f) { this.__rc_handler = typeof f === "function" ? f : null; this.start(); }
  }
  const portArrived = (port, m) => { if (port.__rc_on || port.__rc_gone) portDeliver(port, m); else port.__rc_queue.push(m); };
  const portDeliver = (port, m) => setTimeout(() => {
    if (port.__rc_gone) { if (port.__rc_gid) { const p = m.json === undefined ? packMessage(m.data) : m; H.portReturn(port.__rc_gid, p.json, p.buffers.map(b => b instanceof ArrayBuffer ? new Uint8Array(b) : b), p.ports); } return; }
    const got = m.json === undefined ? m : unpackMessage(m.json, m.buffers.map(b => b instanceof ArrayBuffer ? b : b.slice().buffer), m.ports);
    port.dispatchEvent(messageEvent(got.data, got.ports, "", null));
  }, 0);
  function movePort(p) {
    if (!p.__rc_gid) {
      const [a, b] = H.portPair(), o = p.__rc_other;
      p.__rc_gid = a;
      if (o) { o.__rc_gid = b; o.__rc_other = null; PORTS.set(b, o); H.portOwn(b, true); }
    } else H.portOwn(p.__rc_gid, false);
    PORTS.delete(p.__rc_gid);
    p.__rc_other = null; p.__rc_gone = true;
    for (const m of p.__rc_queue.splice(0)) portDeliver(p, m);
    return p.__rc_gid;
  }
  function heldPort(gid) { const p = new MessagePort(PORTS); p.__rc_gid = gid; PORTS.set(gid, p); H.portOwn(gid, true); return p; }
  H.hookPort = function (gid, json, buffers, ports) { const p = PORTS.get(gid); if (p instanceof BroadcastChannel) { if (p.__rc_bc) p.dispatchEvent(messageEvent(unpackMessage(json, buffers, []).data, [], G.location.origin, null)); } else if (p) portArrived(p, { json, buffers, ports }); };
  class MessageChannel {
    constructor() {
      const a = new MessagePort(PORTS), b = new MessagePort(PORTS);
      a.__rc_other = b; b.__rc_other = a;
      Object.defineProperty(this, "port1", { value: a, enumerable: true, configurable: true }); Object.defineProperty(this, "port2", { value: b, enumerable: true, configurable: true });
    }
  }
  // Workers: a script in a sandbox and thread of its own.
  const WORKERS = new Map();
  const startWorker = (what, url, o, name) => {
    url = String(url);
    let abs; try { abs = new URL(url, DOC.baseURI).href; } catch (e) { throw new DOMException("Failed to construct '" + what + "': '" + url + "' is not a valid URL", "SyntaxError"); }
    const blob = BLOB_URLS.get(abs.split("#")[0]);
    const id = H.workerNew(abs, !!o && o.type === "module", name, blob instanceof Blob ? blob.__rc_s : null);
    if (id === -1) throw new DOMException("Failed to construct '" + what + "': '" + url + "' is not a valid URL", "SyntaxError");
    if (id < 0) throw new DOMException("Failed to construct '" + what + "': '" + url + "' is of another origin", "SecurityError");
    return id;
  };
  const workerFailed = w => setTimeout(() => w.dispatchEvent(new ErrorEvent("error", { message: "Too many workers", cancelable: true })), 0);
  class Worker extends EventTarget {
    constructor(url, o) {
      if (!arguments.length) throw new TypeError("Worker constructor: At least 1 argument required, but only 0 passed");
      super();
      hidden(this, "__rc_win", startWorker("Worker", url, o, String(o && o.name !== undefined ? o.name : "")));
      if (this.__rc_win) WORKERS.set(this.__rc_win, this); else workerFailed(this);
    }
    postMessage(message, transfer) {
      if (!arguments.length) throw new TypeError("Worker.postMessage: At least 1 argument required, but only 0 passed");
      const p = packMessage(message, transfer ? [...(transfer[Symbol.iterator] ? transfer : transfer.transfer || [])] : []);
      if (WORKERS.has(this.__rc_win)) H.winPost(this.__rc_win, "*", p.json, p.buffers, p.ports);
    }
    terminate() { WORKERS.delete(this.__rc_win); H.workerEnd(this.__rc_win); }
  }
  // Shared among the scripts of one document only.
  const SHARED = new Map();
  class SharedWorker extends EventTarget {
    constructor(url, o) {
      if (!arguments.length) throw new TypeError("SharedWorker constructor: At least 1 argument required, but only 0 passed");
      super();
      if (typeof o === "string") o = { name: o };
      const name = String(o && o.name !== undefined ? o.name : ""), key = name + " " + new URL(String(url), DOC.baseURI).href;
      let id = SHARED.get(key);
      if (!id) { id = startWorker("SharedWorker", url, o, name); if (id) { SHARED.set(key, id); WORKERS.set(id, this); } else workerFailed(this); }
      const c = new MessageChannel();
      Object.defineProperty(this, "port", { value: c.port1, enumerable: true, configurable: true });
      const p = packMessage({ "\0connect": 1 }, [c.port2]);
      H.winPost(id, "*", p.json, p.buffers, p.ports);
    }
  }
  H.hookWorkerError = function (id, text) {
    const w = WORKERS.get(id); if (!w) return;
    const [message, ...stack] = text.split("\n"), at = /@(.*):(\d+):(\d+)$/.exec(stack[0] || "") || [];
    const ev = new ErrorEvent("error", { message, filename: at[1] || "", lineno: +at[2] || 0, colno: +at[3] || 0, cancelable: true });
    if (w.dispatchEvent(ev)) H.log(2, "Uncaught (in worker) " + text);
  };
  // What a worker's global object has besides the language itself.
  const WORKER_GLOBALS = new Set(("self globalThis name origin location navigator performance crypto console isSecureContext crossOriginIsolated caches indexedDB "
    + "setTimeout setInterval clearTimeout clearInterval queueMicrotask requestAnimationFrame cancelAnimationFrame fetch structuredClone reportError btoa atob createImageBitmap "
    + "addEventListener removeEventListener dispatchEvent onerror onmessage onmessageerror onrejectionhandled onunhandledrejection ononline onoffline onlanguagechange "
    + "Event ErrorEvent MessageEvent CloseEvent ProgressEvent CustomEvent PromiseRejectionEvent EventTarget EventSource DOMException DOMStringList DOMRect DOMRectReadOnly DOMPoint DOMPointReadOnly DOMMatrix DOMMatrixReadOnly DOMQuad "
    + "Headers Request Response XMLHttpRequest XMLHttpRequestEventTarget XMLHttpRequestUpload WebSocket AbortController AbortSignal FormData Blob File FileList FileReader FileReaderSync URL URLSearchParams "
    + "TextEncoder TextDecoder TextEncoderStream TextDecoderStream CompressionStream DecompressionStream ReadableStream ReadableStreamDefaultReader ReadableStreamBYOBReader ReadableStreamDefaultController ReadableByteStreamController ReadableStreamBYOBRequest WritableStream WritableStreamDefaultWriter WritableStreamDefaultController TransformStream TransformStreamDefaultController ByteLengthQueuingStrategy CountQueuingStrategy "
    + "Crypto CryptoKey SubtleCrypto Performance PerformanceEntry PerformanceMark PerformanceMeasure PerformanceObserver PerformanceObserverEntryList PerformanceResourceTiming PerformanceServerTiming "
    + "ImageData ImageBitmap ImageBitmapRenderingContext OffscreenCanvas OffscreenCanvasRenderingContext2D Path2D CanvasGradient CanvasPattern TextMetrics "
    + "WebGLRenderingContext WebGL2RenderingContext WebGLActiveInfo WebGLBuffer WebGLContextEvent WebGLFramebuffer WebGLProgram WebGLQuery WebGLRenderbuffer WebGLSampler WebGLShader WebGLShaderPrecisionFormat WebGLSync WebGLTexture WebGLTransformFeedback WebGLUniformLocation WebGLVertexArrayObject "
    + "Worker MessageChannel MessagePort BroadcastChannel IDBCursor IDBCursorWithValue IDBDatabase IDBFactory IDBIndex IDBKeyRange IDBObjectStore IDBOpenDBRequest IDBRequest IDBTransaction IDBVersionChangeEvent Cache CacheStorage StorageManager Permissions PermissionStatus Lock LockManager NetworkInformation").split(" "));
  H.hookWorkerScope = function () {
    delete H.hookWorkerScope;
    const web = new Set([...IFACE_TABLE.map(r => r[0]), ...Object.keys(globals), ...PLATFORM_GLOBALS.filter(k => /^on|^[a-z]/.test(k) || /^(HTML|SVG|CSS|Web|Media|Audio|Video|Text[A-Z]|DOM|IDB|Navigator|Speech)/.test(k))]);
    const js = new Set("Intl eval isFinite isNaN parseFloat parseInt decodeURI decodeURIComponent encodeURI encodeURIComponent escape unescape undefined".split(" "));
    const define = (k, value) => Object.defineProperty(G, k, { value, writable: true, configurable: true, enumerable: false });
    for (const k of Object.getOwnPropertyNames(G)) if (web.has(k) && !js.has(k) && !WORKER_GLOBALS.has(k)) delete G[k];
    // The page's own classes for these stay out of sight.
    for (const k of ["window", "document", "top", "parent", "frames", "localStorage", "sessionStorage", "history", "screen"]) if (k in G) { try { Object.defineProperty(G, k, { value: undefined, configurable: true }); } catch (e) {} delete G[k]; }
    const view = (C, src, keys) => { const o = Object.create(C.prototype); for (const k of keys) { const d = Object.getOwnPropertyDescriptor({ get [k]() { return src[k]; } }, k); Object.defineProperty(C.prototype, k, { get: d.get, enumerable: true, configurable: true }); } markNatives(C.prototype); return o; };
    class WorkerNavigator { constructor() { illegal(); } }
    class WorkerLocation { constructor() { illegal(); } toString() { return this.href; } }
    class WorkerGlobalScope extends EventTarget { constructor() { illegal(); } }
    class DedicatedWorkerGlobalScope extends WorkerGlobalScope {}
    const nav = G.navigator, loc = G.location;
    define("navigator", view(WorkerNavigator, nav, ["userAgent", "appCodeName", "appName", "appVersion", "platform", "product", "language", "languages", "onLine", "hardwareConcurrency", "deviceMemory", "permissions", "storage", "locks", "mediaCapabilities", "connection", "userAgentData", "gpu", "globalPrivacyControl"].filter(k => k in nav)));
    Object.defineProperty(G, "location", { value: view(WorkerLocation, loc, ["href", "origin", "protocol", "host", "hostname", "port", "pathname", "search", "hash"]), configurable: true, enumerable: true });
    Object.setPrototypeOf(G, DedicatedWorkerGlobalScope.prototype);
    let onmessage = null;
    const scope = {
      WorkerNavigator, WorkerLocation, WorkerGlobalScope, DedicatedWorkerGlobalScope, self: G,
      importScripts(...urls) { for (const u of urls.map(u => { try { return new URL(String(u), H.url()).href; } catch (e) { throw new DOMException("importScripts: '" + u + "' is not a valid URL", "SyntaxError"); } })) { const b = BLOB_URLS.get(u); if (b instanceof Blob) (0, eval)(b.__rc_s); else H.importScript(u); } },
      postMessage(message, transfer) { const p = packMessage(message, transfer ? [...(transfer[Symbol.iterator] ? transfer : transfer.transfer || [])] : []); H.winPost(PARENT_WIN, "*", p.json, p.buffers, p.ports); },
      close() { H.workerClose(); },
    };
    for (const k of Object.keys(scope)) define(k, scope[k]);
    markNatives(G);
  };
  H.hookMessage = function (from, origin, json, buffers, ports) {
    const m = unpackMessage(json, buffers, ports), w = WORKERS.get(from);
    if (w) { w.dispatchEvent(messageEvent(m.data, m.ports, "", null)); return; }
    if (H.isWorker) {
      if (m.data && m.data["\0connect"] && m.ports.length) { G.dispatchEvent(messageEvent("", m.ports, "", m.ports[0], "connect")); return; }
      G.dispatchEvent(messageEvent(m.data, m.ports, "", null)); return;
    }
    G.dispatchEvent(messageEvent(m.data, m.ports, origin, windowOf(from)));
  };
  // window[0], window.name-of-a-frame
  let FRAME_KEYS = 0;
  function nameFrames() {
    const list = DOC.getElementsByTagName("iframe"), n = list.length;
    for (; FRAME_KEYS < n; FRAME_KEYS++) {
      const i = FRAME_KEYS;
      Object.defineProperty(G, i, { get() { const f = DOC.getElementsByTagName("iframe")[i]; return f ? f.contentWindow : undefined; }, configurable: true, enumerable: true });
    }
    for (let i = 0; i < n; i++) {
      const name = list[i].getAttribute("name");
      if (!name || name in G) continue;
      Object.defineProperty(G, name, {
        get() { for (const f of DOC.getElementsByTagName("iframe")) if (f.getAttribute("name") === name) return f.contentWindow; return undefined; },
        set(v) { Object.defineProperty(G, name, { value: v, writable: true, configurable: true, enumerable: true }); }, configurable: true, enumerable: false,
      });
    }
  }
  const customElements = {
    define(name, C, opts) {
      name = String(name);
      if (CE.has(name)) throw new DOMException("'" + name + "' has already been defined", "NotSupportedError");
      if (opts && opts.extends) return; // customized built-ins are not supported
      const observed = Array.isArray(C.observedAttributes) ? C.observedAttributes.map(String) : [];
      const def = { C, observed };
      CE.set(name, def); CE_BY_CTOR.set(C, name);
      // Upgrade elements that already exist.
      for (const id of H.query(0, name, false) || []) {
        const el = upgrade(id, def);
        ceCall(el, "connectedCallback");
      }
      const w = CE_WAIT.get(name); if (w) { CE_WAIT.delete(name); w.forEach(r => r(C)); }
    },
    get(name) { const d = CE.get(String(name)); return d ? d.C : undefined; },
    getName(C) { return CE_BY_CTOR.get(C) || null; },
    whenDefined(name) {
      name = String(name);
      if (CE.has(name)) return Promise.resolve(CE.get(name).C);
      return new Promise(r => { const l = CE_WAIT.get(name) || []; l.push(r); CE_WAIT.set(name, l); });
    },
    upgrade(root) { if (root && (root.nodeType === 1 || root.nodeType === 11)) ceUpgradeTree(root); },
  };
  // The page text selection (made by the user; ranges are not modelled).
  // --- DOM Range and Selection -----------------------------------------
  // Ranges are boundary points over the DOM; the page's highlighted
  // selection is kept by the engine (in layout terms) and converted both
  // ways through H.domSelection / H.selectDom. Offsets in text nodes are
  // UTF-16 here and chars on the engine side.
  const isCharData = n => n.nodeType === 3 || n.nodeType === 4 || n.nodeType === 7 || n.nodeType === 8;
  const nodeLength = n => isCharData(n) ? (n.data || "").length : n.childNodes.length;
  const childIndex = n => { let i = 0; for (let c = n.previousSibling; c; c = c.previousSibling) i++; return i; };
  const rootOf = n => { while (n.parentNode) n = n.parentNode; return n; };
  const inclContains = (a, b) => { for (let x = b; x; x = x.parentNode) if (x === a) return true; return false; };
  const u16ToChars = (n, o) => n.nodeType === 3 ? Array.from(n.data.slice(0, o)).length : o;
  const charsToU16 = (n, c) => {
    if (n.nodeType !== 3) return c;
    const d = n.data; let i = 0;
    while (c > 0 && i < d.length) { i += d.codePointAt(i) > 0xffff ? 2 : 1; c--; }
    return i;
  };
  // Position of boundary point (a, ao) relative to (b, bo): -1, 0 or 1.
  function cmpPoints(a, ao, b, bo) {
    if (a === b) return ao === bo ? 0 : ao < bo ? -1 : 1;
    if (inclContains(a, b)) {
      let c = b; while (c.parentNode !== a) c = c.parentNode;
      return childIndex(c) < ao ? 1 : -1;
    }
    if (inclContains(b, a)) return -cmpPoints(b, bo, a, ao);
    const pos = a.compareDocumentPosition(b);
    return pos & 4 ? -1 : 1;
  }
  function checkPoint(n, o) {
    if (!n || typeof n.nodeType !== "number") throw new TypeError("Argument 1 is not an object.");
    if (n.nodeType === 10) throw new DOMException("The supplied node is incorrect or has an incorrect ancestor for this operation.", "InvalidNodeTypeError");
    if (o > nodeLength(n)) throw new DOMException("The index is not in the allowed range.", "IndexSizeError");
  }
  class AbstractRange {
    constructor() { if (new.target === AbstractRange) throw new TypeError("Illegal constructor."); }
    get startContainer() { return this.__s[0]; }
    get startOffset() { return this.__s[1]; }
    get endContainer() { return this.__e[0]; }
    get endOffset() { return this.__e[1]; }
    get collapsed() { return this.__s[0] === this.__e[0] && this.__s[1] === this.__e[1]; }
  }
  class StaticRange extends AbstractRange {
    constructor(init) {
      super();
      if (!init || typeof init !== "object") throw new TypeError("StaticRange constructor: Argument 1 is not an object.");
      for (const k of ["startContainer", "endContainer"]) if (init[k] && (init[k].nodeType === 10 || init[k].nodeType === 2)) throw new DOMException("Invalid container", "InvalidNodeTypeError");
      this.__s = [init.startContainer, init.startOffset >>> 0]; this.__e = [init.endContainer, init.endOffset >>> 0];
    }
  }
  class Range extends AbstractRange {
    constructor() { super(); this.__s = [DOC, 0]; this.__e = [DOC, 0]; }
    // Offsets clamp to the current node length (ranges are not live here).
    get startOffset() { return Math.min(this.__s[1], nodeLength(this.__s[0])); }
    get endOffset() { return Math.min(this.__e[1], nodeLength(this.__e[0])); }
    get commonAncestorContainer() { let a = this.__s[0]; while (a && !inclContains(a, this.__e[0])) a = a.parentNode; return a; }
    __sync() { if (SEL.range === this) selApply(); }
    setStart(n, o) {
      o = o >>> 0; checkPoint(n, o);
      this.__s = [n, o];
      if (rootOf(n) !== rootOf(this.__e[0]) || cmpPoints(n, o, this.__e[0], this.__e[1]) > 0) this.__e = [n, o];
      this.__sync();
    }
    setEnd(n, o) {
      o = o >>> 0; checkPoint(n, o);
      this.__e = [n, o];
      if (rootOf(n) !== rootOf(this.__s[0]) || cmpPoints(this.__s[0], this.__s[1], n, o) > 0) this.__s = [n, o];
      this.__sync();
    }
    __parentOf(n) { const p = n && n.parentNode; if (!p) throw new DOMException("The node has no parent.", "InvalidNodeTypeError"); return p; }
    setStartBefore(n) { this.setStart(this.__parentOf(n), childIndex(n)); }
    setStartAfter(n) { this.setStart(this.__parentOf(n), childIndex(n) + 1); }
    setEndBefore(n) { this.setEnd(this.__parentOf(n), childIndex(n)); }
    setEndAfter(n) { this.setEnd(this.__parentOf(n), childIndex(n) + 1); }
    collapse(toStart) { if (toStart) this.__e = this.__s.slice(); else this.__s = this.__e.slice(); this.__sync(); }
    selectNode(n) { const p = this.__parentOf(n), i = childIndex(n); this.__s = [p, i]; this.__e = [p, i + 1]; this.__sync(); }
    selectNodeContents(n) {
      if (!n || n.nodeType === 10) throw new DOMException("Invalid node", "InvalidNodeTypeError");
      this.__s = [n, 0]; this.__e = [n, nodeLength(n)]; this.__sync();
    }
    compareBoundaryPoints(how, src) {
      if (!(src instanceof Range)) throw new TypeError("Argument 2 is not a Range.");
      if (how > 3) throw new DOMException("Bad comparison type", "NotSupportedError");
      if (rootOf(this.__s[0]) !== rootOf(src.__s[0])) throw new DOMException("Ranges are in different documents", "WrongDocumentError");
      const [a, b] = [[this.__s, src.__s], [this.__e, src.__s], [this.__e, src.__e], [this.__s, src.__e]][how];
      return cmpPoints(a[0], a[1], b[0], b[1]);
    }
    comparePoint(n, o) {
      if (rootOf(n) !== rootOf(this.__s[0])) throw new DOMException("Node is in another document", "WrongDocumentError");
      o = o >>> 0; checkPoint(n, o);
      if (cmpPoints(n, o, this.__s[0], this.__s[1]) < 0) return -1;
      if (cmpPoints(n, o, this.__e[0], this.__e[1]) > 0) return 1;
      return 0;
    }
    isPointInRange(n, o) {
      if (!n || rootOf(n) !== rootOf(this.__s[0])) return false;
      o = o >>> 0; checkPoint(n, o);
      return cmpPoints(n, o, this.__s[0], this.__s[1]) >= 0 && cmpPoints(n, o, this.__e[0], this.__e[1]) <= 0;
    }
    intersectsNode(n) {
      if (rootOf(n) !== rootOf(this.__s[0])) return false;
      const p = n.parentNode;
      if (!p) return true;
      const i = childIndex(n);
      return cmpPoints(p, i, this.__e[0], this.__e[1]) < 0 && cmpPoints(p, i + 1, this.__s[0], this.__s[1]) > 0;
    }
    __contains(n) {
      const p = n.parentNode;
      if (!p) return false;
      const i = childIndex(n);
      return cmpPoints(p, i, this.__s[0], this.__s[1]) >= 0 && cmpPoints(p, i + 1, this.__e[0], this.__e[1]) <= 0;
    }
    toString() {
      const [sc, so] = [this.__s[0], this.startOffset], [ec, eo] = [this.__e[0], this.endOffset];
      if (sc === ec && sc.nodeType === 3) return sc.data.slice(so, eo);
      let out = sc.nodeType === 3 ? sc.data.slice(so) : "";
      const root = this.commonAncestorContainer;
      const walk = n => {
        for (let c = n.firstChild; c; c = c.nextSibling) {
          if (c.nodeType === 3) { if (c !== sc && c !== ec && this.__contains(c)) out += c.data; }
          else if (c.firstChild && this.intersectsNode(c)) walk(c);
        }
      };
      if (root) walk(root);
      if (ec.nodeType === 3 && ec !== sc) out += ec.data.slice(0, eo);
      return out;
    }
    __contents(extract) {
      const doc = DOC, frag = doc.createDocumentFragment();
      if (this.collapsed) return frag;
      const [sc, so] = [this.__s[0], this.startOffset], [ec, eo] = [this.__e[0], this.endOffset];
      if (sc === ec && isCharData(sc)) {
        const c = sc.cloneNode(false); c.data = sc.data.slice(so, eo); frag.appendChild(c);
        if (extract) { sc.data = sc.data.slice(0, so) + sc.data.slice(eo); this.__e = [sc, so]; }
        return frag;
      }
      const common = this.commonAncestorContainer;
      const kids = Array.from(common.childNodes);
      const firstPartial = inclContains(sc, ec) ? null : kids.find(c => inclContains(c, sc)) || null;
      const lastPartial = inclContains(ec, sc) ? null : kids.slice().reverse().find(c => inclContains(c, ec)) || null;
      const contained = kids.filter(c => this.__contains(c));
      let nn = sc, no = so;
      if (extract && !inclContains(sc, ec)) {
        let ref = sc;
        while (ref.parentNode && !inclContains(ref.parentNode, ec)) ref = ref.parentNode;
        nn = ref.parentNode; no = childIndex(ref) + 1;
      }
      const sub = (s, e) => { const r = new Range(); r.__s = s; r.__e = e; return r.__contents(extract); };
      if (firstPartial) {
        if (isCharData(firstPartial)) {
          const c = firstPartial.cloneNode(false); c.data = sc.data.slice(so); frag.appendChild(c);
          if (extract) sc.data = sc.data.slice(0, so);
        } else {
          const c = firstPartial.cloneNode(false); frag.appendChild(c);
          c.appendChild(sub([sc, so], [firstPartial, nodeLength(firstPartial)]));
        }
      }
      for (const k of contained) frag.appendChild(extract ? k : k.cloneNode(true));
      if (lastPartial) {
        if (isCharData(lastPartial)) {
          const c = lastPartial.cloneNode(false); c.data = ec.data.slice(0, eo); frag.appendChild(c);
          if (extract) ec.data = ec.data.slice(eo);
        } else {
          const c = lastPartial.cloneNode(false); frag.appendChild(c);
          c.appendChild(sub([lastPartial, 0], [ec, eo]));
        }
      }
      if (extract) { this.__s = [nn, no]; this.__e = [nn, no]; }
      return frag;
    }
    cloneContents() { return this.__contents(false); }
    extractContents() { const f = this.__contents(true); this.__sync(); return f; }
    deleteContents() { this.__contents(true); this.__sync(); }
    insertNode(node) {
      const [sc, so] = [this.__s[0], this.startOffset];
      if (sc.nodeType === 8 || sc.nodeType === 7 || (sc.nodeType === 3 && !sc.parentNode) || sc === node)
        throw new DOMException("Cannot insert here", "HierarchyRequestError");
      let ref = sc.nodeType === 3 ? sc : sc.childNodes[so] || null;
      const parent = ref ? ref.parentNode : sc;
      if (sc.nodeType === 3) {
        if (sc.splitText) ref = sc.splitText(so);
        else { const t = DOC.createTextNode(sc.data.slice(so)); sc.data = sc.data.slice(0, so); parent.insertBefore(t, sc.nextSibling); ref = t; }
      }
      if (node === ref) ref = ref.nextSibling;
      if (node.parentNode) node.parentNode.removeChild(node);
      let off = ref ? childIndex(ref) : parent.childNodes.length;
      off += node.nodeType === 11 ? node.childNodes.length : 1;
      parent.insertBefore(node, ref);
      if (this.collapsed) this.__e = [parent, off];
      this.__sync();
    }
    surroundContents(n) {
      const f = this.extractContents();
      while (n.firstChild) n.removeChild(n.firstChild);
      this.insertNode(n);
      n.appendChild(f);
      this.selectNode(n);
    }
    cloneRange() { const r = new Range(); r.__s = this.__s.slice(); r.__e = this.__e.slice(); return r; }
    detach() {}
    getClientRects() {
      const [sc, ec] = [this.__s[0], this.__e[0]];
      if (!sc.__rc_id && sc !== DOC) return [];
      const f = H.rangeRects(idOf(sc), u16ToChars(sc, this.startOffset), idOf(ec), u16ToChars(ec, this.endOffset));
      const out = [];
      for (let i = 0; i + 3 < f.length; i += 4) out.push(new DOMRect(f[i] - G.scrollX, f[i + 1] - G.scrollY, f[i + 2], f[i + 3]));
      if (!out.length && this.collapsed && sc.nodeType === 1 && sc.getBoundingClientRect) { const r = sc.getBoundingClientRect(); out.push(new DOMRect(r.x, r.y, 0, r.height)); }
      return out;
    }
    getBoundingClientRect() {
      const rs = this.getClientRects();
      if (!rs.length) return new DOMRect(0, 0, 0, 0);
      let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
      for (const r of rs) { x0 = Math.min(x0, r.left); y0 = Math.min(y0, r.top); x1 = Math.max(x1, r.right); y1 = Math.max(y1, r.bottom); }
      return new DOMRect(x0, y0, x1 - x0, y1 - y0);
    }
    createContextualFragment(h) { const t = DOC.createElement("template"); t.innerHTML = h; return t.content; }
  }
  for (const [k, v] of Object.entries({ START_TO_START: 0, START_TO_END: 1, END_TO_END: 2, END_TO_START: 3 })) {
    Object.defineProperty(Range, k, { value: v, enumerable: true });
    Object.defineProperty(Range.prototype, k, { value: v, enumerable: true });
  }

  // The selection: one range plus a direction, synced with the page.
  const SEL = { range: null, backward: false, natKey: "", seenKey: "" };
  const natSel = () => H.domSelection();
  function selApply() {
    const r = SEL.range;
    if (!r || r.collapsed) H.clearSelection();
    else {
      const [a, b] = SEL.backward ? [r.__e, r.__s] : [r.__s, r.__e];
      H.selectDom(idOf(a[0]), u16ToChars(a[0], Math.min(a[1], nodeLength(a[0]))), idOf(b[0]), u16ToChars(b[0], Math.min(b[1], nodeLength(b[0]))));
    }
    SEL.natKey = natSel().join(",");
    selChanged();
  }
  // Pick up a selection the user made with the mouse or keyboard.
  function selRefresh() {
    const nat = natSel(), key = nat.join(",");
    if (key === SEL.natKey) return;
    SEL.natKey = key;
    if (!nat.length) { if (SEL.range && !SEL.range.collapsed) SEL.range = null; return; }
    const a = wrap(nat[0]), f = wrap(nat[2]);
    if (!a || !f) { SEL.range = null; return; }
    const ao = charsToU16(a, nat[1]), fo = charsToU16(f, nat[3]);
    const r = new Range();
    SEL.backward = cmpPoints(a, ao, f, fo) > 0;
    if (SEL.backward) { r.__s = [f, fo]; r.__e = [a, ao]; } else { r.__s = [a, ao]; r.__e = [f, fo]; }
    SEL.range = r;
  }
  let SEL_EVENT = false;
  function selChanged() {
    if (SEL_EVENT) return;
    SEL_EVENT = true;
    setTimeout(() => { SEL_EVENT = false; SEL.seenKey = SEL.natKey; DOC.dispatchEvent(new Event("selectionchange")); }, 0);
  }
  // After user input: fire selectionchange if the page selection moved.
  function selAfterInput() {
    const key = natSel().join(",");
    if (key !== SEL.seenKey) { SEL.seenKey = key; selRefresh(); DOC.dispatchEvent(new Event("selectionchange")); }
    fieldSelAfterInput();
  }
  // A text field's selection changed by the user: selectionchange at the
  // field (bubbling, as in Firefox and Chrome) and select when text is
  // selected.
  const FIELD_SEEN = { el: null, key: "" };
  function fieldSelAfterInput() {
    const el = DOC.activeElement;
    if (!el || !(el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement)) { FIELD_SEEN.el = null; return; }
    const s = H.fieldSel(el.__rc_id), key = s.join(",");
    if (FIELD_SEEN.el === el && FIELD_SEEN.key === key) return;
    const first = FIELD_SEEN.el !== el;
    FIELD_SEEN.el = el; FIELD_SEEN.key = key;
    if (first && s[0] === s[1]) return;
    el.dispatchEvent(new Event("selectionchange", { bubbles: true }));
    if (s[0] !== s[1]) el.dispatchEvent(new Event("select", { bubbles: true }));
  }
  class Selection {
    constructor() { throw new TypeError("Illegal constructor."); }
    get rangeCount() { selRefresh(); return SEL.range ? 1 : 0; }
    get isCollapsed() { selRefresh(); return !SEL.range || SEL.range.collapsed; }
    get type() { selRefresh(); return !SEL.range ? "None" : SEL.range.collapsed ? "Caret" : "Range"; }
    get direction() { selRefresh(); return !SEL.range || SEL.range.collapsed ? "none" : SEL.backward ? "backward" : "forward"; }
    get anchorNode() { selRefresh(); return SEL.range ? (SEL.backward ? SEL.range.__e : SEL.range.__s)[0] : null; }
    get anchorOffset() { selRefresh(); return SEL.range ? (SEL.backward ? SEL.range.endOffset : SEL.range.startOffset) : 0; }
    get focusNode() { selRefresh(); return SEL.range ? (SEL.backward ? SEL.range.__s : SEL.range.__e)[0] : null; }
    get focusOffset() { selRefresh(); return SEL.range ? (SEL.backward ? SEL.range.startOffset : SEL.range.endOffset) : 0; }
    getRangeAt(i) {
      selRefresh();
      if (!SEL.range || i !== 0) throw new DOMException("Selection.getRangeAt: " + i + " is out of range", "IndexSizeError");
      return SEL.range;
    }
    addRange(r) {
      if (!(r instanceof Range)) throw new TypeError("Selection.addRange: Argument 1 does not implement interface Range.");
      selRefresh();
      if (SEL.range && !SEL.range.collapsed) return;
      SEL.range = r; SEL.backward = false; selApply();
    }
    removeRange(r) { if (r === SEL.range) this.removeAllRanges(); else throw new DOMException("Range not in selection", "NotFoundError"); }
    removeAllRanges() { SEL.range = null; selApply(); }
    empty() { this.removeAllRanges(); }
    collapse(n, o) {
      if (n === null || n === undefined) return this.removeAllRanges();
      o = (o || 0) >>> 0; checkPoint(n, o);
      const r = new Range(); r.__s = [n, o]; r.__e = [n, o]; SEL.range = r; SEL.backward = false; selApply();
    }
    setPosition(n, o) { this.collapse(n, o); }
    collapseToStart() { selRefresh(); if (!SEL.range) throw new DOMException("No selection", "InvalidStateError"); this.collapse(SEL.range.__s[0], SEL.range.startOffset); }
    collapseToEnd() { selRefresh(); if (!SEL.range) throw new DOMException("No selection", "InvalidStateError"); this.collapse(SEL.range.__e[0], SEL.range.endOffset); }
    extend(n, o) {
      selRefresh();
      if (!SEL.range) throw new DOMException("No selection", "InvalidStateError");
      o = (o || 0) >>> 0; checkPoint(n, o);
      const anchor = SEL.backward ? SEL.range.__e : SEL.range.__s;
      this.setBaseAndExtent(anchor[0], anchor[1], n, o);
    }
    setBaseAndExtent(an, ao, fn, fo) {
      ao = ao >>> 0; fo = fo >>> 0; checkPoint(an, ao); checkPoint(fn, fo);
      const r = new Range();
      SEL.backward = rootOf(an) === rootOf(fn) && cmpPoints(an, ao, fn, fo) > 0;
      if (SEL.backward) { r.__s = [fn, fo]; r.__e = [an, ao]; } else { r.__s = [an, ao]; r.__e = [fn, fo]; }
      SEL.range = r; selApply();
    }
    selectAllChildren(n) {
      if (!n || n.nodeType === 10) throw new DOMException("Invalid node", "InvalidNodeTypeError");
      const r = new Range(); r.__s = [n, 0]; r.__e = [n, nodeLength(n)]; SEL.range = r; SEL.backward = false; selApply();
    }
    containsNode(n, partly) {
      selRefresh();
      if (!SEL.range || !n) return false;
      return partly ? SEL.range.intersectsNode(n) : SEL.range.__contains(n);
    }
    deleteFromDocument() { selRefresh(); if (SEL.range) { SEL.range.deleteContents(); selApply(); } }
    modify() {}
    toString() {
      const f = DOC.activeElement;
      if (f && (f.localName === "input" || f.localName === "textarea")) return H.pageSelection();
      selRefresh();
      if (!SEL.range || SEL.range.collapsed) return "";
      return H.pageSelection() || SEL.range.toString();
    }
  }
  const SELECTION = Object.create(Selection.prototype);
  function getSelection() { return SELECTION; }

  // Interface objects, so `x instanceof Window` and friends work.
  class Window extends EventTarget {}
  const iface = (name, obj) => { const C = { [name]: class {} }[name]; if (obj) Object.setPrototypeOf(obj, C.prototype); return C; };
  const Location = iface("Location", location), History = iface("History", history), Navigator = iface("Navigator", navigator);
  const Screen = iface("Screen", screen), Crypto = iface("Crypto", crypto);
  const extraInterfaces = {};
  // IndexedDB: interface shells here, members from js/idb.js on first use.
  const IDB_SHELLS = {
    IDBFactory: class IDBFactory { constructor() { illegal(); } },
    IDBDatabase: class IDBDatabase extends EventTarget { constructor() { illegal(); super(); } },
    IDBRequest: class IDBRequest extends EventTarget { constructor() { illegal(); super(); } },
    IDBTransaction: class IDBTransaction extends EventTarget { constructor() { illegal(); super(); } },
    IDBObjectStore: class IDBObjectStore { constructor() { illegal(); } },
    IDBIndex: class IDBIndex { constructor() { illegal(); } },
    IDBCursor: class IDBCursor { constructor() { illegal(); } },
    IDBKeyRange: class IDBKeyRange { constructor() { illegal(); } },
    DOMStringList: class DOMStringList { constructor() { illegal(); } },
    IDBVersionChangeEvent: EVENTS.IDBVersionChangeEvent,
  };
  IDB_SHELLS.IDBOpenDBRequest = class IDBOpenDBRequest extends IDB_SHELLS.IDBRequest { constructor() { illegal(); super(); } };
  IDB_SHELLS.IDBCursorWithValue = class IDBCursorWithValue extends IDB_SHELLS.IDBCursor { constructor() { illegal(); super(); } };
  let IDB = null;
  function loadIdb() {
    if (IDB) return IDB;
    IDB = new Function("H", "P", H.idbScript())(H, {
      G, Event, DOMException, reportError, EVENT_PARENT, structuredClone, setTimeout, I: IDB_SHELLS, Blob, File,
    });
    for (const C of Object.values(IDB_SHELLS)) { markNatives(C); markNatives(C.prototype); }
    markNatives(IDB.factory);
    return IDB;
  }
  {
    // Placeholders until the module is loaded, so feature checks see the members.
    const M = {
      IDBFactory: [[], ["open", "deleteDatabase", "databases", "cmp"]],
      IDBDatabase: [["name", "version", "objectStoreNames", "onabort", "onclose", "onerror", "onversionchange"], ["createObjectStore", "deleteObjectStore", "transaction", "close"]],
      IDBRequest: [["result", "error", "source", "transaction", "readyState", "onsuccess", "onerror"], []],
      IDBOpenDBRequest: [["onblocked", "onupgradeneeded"], []],
      IDBTransaction: [["objectStoreNames", "mode", "durability", "db", "error", "onabort", "oncomplete", "onerror"], ["objectStore", "commit", "abort"]],
      IDBObjectStore: [["name", "keyPath", "indexNames", "transaction", "autoIncrement"], ["put", "add", "delete", "clear", "get", "getKey", "getAll", "getAllKeys", "count", "openCursor", "openKeyCursor", "index", "createIndex", "deleteIndex"]],
      IDBIndex: [["name", "objectStore", "keyPath", "multiEntry", "unique"], ["get", "getKey", "getAll", "getAllKeys", "count", "openCursor", "openKeyCursor"]],
      IDBCursor: [["source", "direction", "key", "primaryKey", "request"], ["advance", "continue", "continuePrimaryKey", "update", "delete"]],
      IDBCursorWithValue: [["value"], []],
      IDBKeyRange: [["lower", "upper", "lowerOpen", "upperOpen"], ["includes"]],
      DOMStringList: [["length"], ["item", "contains"]],
    };
    for (const n of Object.keys(M)) {
      const P = IDB_SHELLS[n].prototype;
      for (const k of M[n][0]) Object.defineProperty(P, k, { get() { loadIdb(); return this[k]; }, set(v) { loadIdb(); this[k] = v; }, enumerable: true, configurable: true });
      for (const k of M[n][1]) Object.defineProperty(P, k, { value: function (...a) { loadIdb(); return this[k](...a); }, writable: true, enumerable: true, configurable: true });
    }
    for (const k of ["only", "lowerBound", "upperBound", "bound"])
      Object.defineProperty(IDB_SHELLS.IDBKeyRange, k, { value: function (...a) { return loadIdb().keyRange[k](...a); }, writable: true, enumerable: true, configurable: true });
  }
  extraInterfaces.CDATASection = class CDATASection extends Text {};
  extraInterfaces.ProcessingInstruction = class ProcessingInstruction extends CharacterData { get target() { return ""; } };
  for (const n of ["StyleSheet", "CSSRule", "CSSStyleRule", "CSSMediaRule", "MediaQueryList", "Selection", "Range", "StaticRange",
    "TreeWalker", "NodeIterator", "NodeFilter", "XPathResult", "XPathEvaluator", "SubtleCrypto", "CryptoKey", "WebSocket", "EventSource",
    "IDBFactory", "IDBDatabase", "IDBRequest", "IDBKeyRange", "PerformanceEntry", "PerformanceNavigationTiming",
    "PerformanceResourceTiming", "PerformanceMark", "PerformanceMeasure", "PerformanceLongTaskTiming", "PerformancePaintTiming",
    "RTCPeerConnection", "ReadableStream", "WritableStream", "TransformStream", "CompressionStream",
    "DecompressionStream", "CanvasRenderingContext2D", "WebGLRenderingContext", "WebGL2RenderingContext", "ImageData", "ImageBitmap",
    "OffscreenCanvas", "Path2D", "DOMMatrix", "DOMMatrixReadOnly", "DOMPoint", "DOMPointReadOnly", "DOMQuad", "ElementInternals",
    "CustomElementRegistry", "ShadowRoot", "HTMLFieldSetElement", "HTMLLegendElement", "HTMLDataListElement", "HTMLOutputElement",
    "HTMLProgressElement", "HTMLMeterElement", "HTMLMapElement", "HTMLAreaElement", "HTMLTableCaptionElement",
    "HTMLTableColElement", "HTMLQuoteElement", "HTMLModElement", "HTMLMenuElement", "HTMLBaseElement", "HTMLFrameSetElement",
    "HTMLFrameElement", "HTMLMarqueeElement", "HTMLParamElement", "HTMLTrackElement", "HTMLDListElement", "HTMLDataElement",
    "SVGGraphicsElement", "SVGPathElement", "SVGGElement", "SVGUseElement", "SVGSymbolElement", "SVGImageElement", "SVGTextElement",
    "SVGAnimatedString", "SVGRectElement", "SVGCircleElement", "MathMLElement", "FileReader", "FileList", "Clipboard", "ClipboardItem",
    "DataTransfer", "Gamepad", "Geolocation", "PushManager", "ServiceWorkerContainer", "Cache", "CacheStorage", "Lock", "LockManager",
    "Permissions", "PermissionStatus", "VisualViewport", "BarProp", "External", "Plugin", "PluginArray", "MimeType", "MimeTypeArray",
    "TextTrack", "VideoTrack", "AudioTrack", "AnimationTimeline", "DocumentTimeline", "ScrollTimeline", "Highlight", "Sanitizer", "TrustedHTML",
    "TrustedScript", "TrustedScriptURL", "TrustedTypePolicy", "TrustedTypePolicyFactory", "ReportingObserver", "Report",
    // Further interfaces Firefox exposes on window (stubs unless implemented above).
    "SVGAElement", "SVGAngle", "SVGAnimateElement", "SVGAnimateMotionElement", "SVGAnimateTransformElement", "SVGAnimatedAngle",
    "SVGAnimatedBoolean", "SVGAnimatedEnumeration", "SVGAnimatedInteger", "SVGAnimatedLength", "SVGAnimatedLengthList",
    "SVGAnimatedNumber", "SVGAnimatedNumberList", "SVGAnimatedPreserveAspectRatio", "SVGAnimatedRect", "SVGAnimatedTransformList",
    "SVGAnimationElement", "SVGClipPathElement", "SVGComponentTransferFunctionElement", "SVGDefsElement", "SVGDescElement",
    "SVGEllipseElement", "SVGFEBlendElement", "SVGFEColorMatrixElement", "SVGFEComponentTransferElement", "SVGFECompositeElement",
    "SVGFEConvolveMatrixElement", "SVGFEDiffuseLightingElement", "SVGFEDisplacementMapElement", "SVGFEDistantLightElement",
    "SVGFEDropShadowElement", "SVGFEFloodElement", "SVGFEFuncAElement", "SVGFEFuncBElement", "SVGFEFuncGElement", "SVGFEFuncRElement",
    "SVGFEGaussianBlurElement", "SVGFEImageElement", "SVGFEMergeElement", "SVGFEMergeNodeElement", "SVGFEMorphologyElement",
    "SVGFEOffsetElement", "SVGFEPointLightElement", "SVGFESpecularLightingElement", "SVGFESpotLightElement", "SVGFETileElement",
    "SVGFETurbulenceElement", "SVGFilterElement", "SVGForeignObjectElement", "SVGGeometryElement", "SVGGradientElement", "SVGLength",
    "SVGLengthList", "SVGLineElement", "SVGLinearGradientElement", "SVGMPathElement", "SVGMarkerElement", "SVGMaskElement", "SVGMatrix",
    "SVGMetadataElement", "SVGNumber", "SVGNumberList", "SVGPatternElement", "SVGPoint", "SVGPointList", "SVGPolygonElement",
    "SVGPolylineElement", "SVGPreserveAspectRatio", "SVGRadialGradientElement", "SVGRect", "SVGScriptElement", "SVGSetElement",
    "SVGStopElement", "SVGStringList", "SVGStyleElement", "SVGSwitchElement", "SVGTSpanElement", "SVGTextContentElement",
    "SVGTextPathElement", "SVGTextPositioningElement", "SVGTitleElement", "SVGTransform", "SVGTransformList", "SVGUnitTypes",
    "SVGViewElement", "SpeechSynthesis", "SpeechSynthesisErrorEvent", "SpeechSynthesisEvent", "SpeechSynthesisUtterance",
    "SpeechSynthesisVoice",
    "AudioProcessingEvent",
    "OfflineAudioCompletionEvent",
    "CSSAnimation", "CSSConditionRule", "CSSContainerRule", "CSSCounterStyleRule",
    "CSSFontFaceRule", "CSSFontFeatureValuesRule", "CSSGroupingRule", "CSSImportRule", "CSSKeyframeRule", "CSSKeyframesRule",
    "CSSLayerBlockRule", "CSSLayerStatementRule", "CSSNamespaceRule", "CSSPageRule", "CSSPropertyRule", "CSSRuleList", "CSSSupportsRule",
    "CSSTransition", "IDBCursor", "IDBCursorWithValue", "IDBIndex", "IDBObjectStore", "IDBOpenDBRequest", "IDBTransaction",
    "IDBVersionChangeEvent", "MediaKeyMessageEvent", "MediaKeySession", "MediaKeyStatusMap", "MediaKeySystemAccess", "MediaKeys",
    "MediaDeviceInfo", "MediaDevices", "MediaRecorder", "MediaSession", "MediaStream", "MediaStreamTrack", "MediaStreamTrackEvent",
    "NavigationPreloadManager", "PaintRequest", "PaintRequestList", "PerformanceEventTiming", "PerformanceServerTiming",
    "PerformanceTiming", "PerformanceNavigation", "ScreenOrientation", "ScrollAreaEvent", "SecurityPolicyViolationEvent",
    "ServiceWorker", "ServiceWorkerRegistration", "SharedWorker", "StorageManager", "Worklet", "XSLTProcessor", "CaretPosition",
    "DeviceMotionEvent", "DeviceOrientationEvent", "Credential", "CredentialsContainer", "PublicKeyCredential", "AuthenticatorResponse",
    "AuthenticatorAttestationResponse", "AuthenticatorAssertionResponse", "GeolocationCoordinates", "GeolocationPosition",
    "GeolocationPositionError", "GamepadButton", "GamepadEvent", "VTTCue", "VTTRegion", "TextTrackCue", "TextTrackCueList",
    "TextTrackList", "VideoTrackList", "AudioTrackList", "TrackEvent", "UserActivation", "WebTransport", "Directory", "FileSystem",
    "FileSystemDirectoryEntry", "FileSystemDirectoryHandle", "FileSystemDirectoryReader", "FileSystemEntry", "FileSystemFileEntry",
    "FileSystemFileHandle", "FileSystemHandle", "FileSystemWritableFileStream", "Lock", "MediaError", "MessageChannel",
    "BroadcastChannel", "ByteLengthQueuingStrategy", "CountQueuingStrategy", "ReadableByteStreamController",
    "ReadableStreamBYOBReader", "ReadableStreamBYOBRequest", "ReadableStreamDefaultController", "ReadableStreamDefaultReader",
    "WritableStreamDefaultController", "WritableStreamDefaultWriter", "TransformStreamDefaultController", "ImageBitmapRenderingContext",
    "OffscreenCanvasRenderingContext2D", "CanvasGradient", "CanvasPattern", "TextMetrics", "WebGLActiveInfo", "WebGLBuffer",
    "WebGLContextEvent", "WebGLFramebuffer", "WebGLProgram", "WebGLQuery", "WebGLRenderbuffer", "WebGLSampler", "WebGLShader",
    "WebGLShaderPrecisionFormat", "WebGLSync", "WebGLTexture", "WebGLTransformFeedback", "WebGLUniformLocation",
    "WebGLVertexArrayObject", "XPathExpression", "KeyEvent", "MutationEvent", "PopupBlockedEvent", "ContentVisibilityAutoStateChangeEvent",
    "ElementInternals", "CustomStateSet", "FragmentDirective", "Navigation", "NavigationHistoryEntry", "NavigateEvent"])
    extraInterfaces[n] = iface(n);
  // Element subclasses must stay in the Element hierarchy.
  for (const n of Object.keys(extraInterfaces)) {
    if (/^HTML.*Element$/.test(n)) extraInterfaces[n] = { [n]: class extends HTMLElement {} }[n];
    else if (/^SVG.*Element$/.test(n)) extraInterfaces[n] = { [n]: class extends SVGElement {} }[n];
  }
  Object.assign(extraInterfaces, IDB_SHELLS);
  Object.assign(extraInterfaces, { PerformanceEntry, PerformanceMark, PerformanceMeasure, PerformanceNavigationTiming,
    PerformanceTiming, PerformanceNavigation, EventCounts, Performance });
  extraInterfaces.ShadowRoot = ShadowRoot;
  Object.assign(extraInterfaces, { ReadableStream, ReadableStreamDefaultReader, ReadableStreamDefaultController, WritableStream, WritableStreamDefaultWriter, WritableStreamDefaultController,
    TransformStream, TransformStreamDefaultController, TextDecoderStream, TextEncoderStream, CompressionStream, DecompressionStream, CountQueuingStrategy, ByteLengthQueuingStrategy });
  Object.assign(extraInterfaces, { TreeWalker, NodeIterator, CustomStateSet });
  Object.assign(extraInterfaces, { CanvasRenderingContext2D, OffscreenCanvasRenderingContext2D, CanvasGradient, CanvasPattern, TextMetrics, Path2D, ImageData,
    ImageBitmap, OffscreenCanvas, DOMMatrix, DOMMatrixReadOnly, DOMPoint, DOMPointReadOnly });
  let TRUSTED_TYPES = null;
  // Trusted Types: policies wrap strings; sinks accept the wrappers through toString.
  {
    const TT_KEY = {};
    const trusted = (name) => {
      const C = { [name]: class {
        constructor(key, v) { if (key !== TT_KEY) throw new TypeError("Illegal constructor."); this.__rc_v = v; }
        toString() { if (!(this instanceof C)) throw new TypeError("'toString' called on an object that does not implement interface " + name + "."); return this.__rc_v; }
        toJSON() { return this.__rc_v; }
      } }[name];
      return C;
    };
    const TrustedHTML = trusted("TrustedHTML"), TrustedScript = trusted("TrustedScript"), TrustedScriptURL = trusted("TrustedScriptURL");
    class TrustedTypePolicy {
      constructor(key, name, rules) { if (key !== TT_KEY) throw new TypeError("Illegal constructor."); this.__rc_name = name; this.__rc_rules = rules; }
      get name() { return this.__rc_name; }
      createHTML(s, ...a) { return this.__rc_make("createHTML", TrustedHTML, s, a); }
      createScript(s, ...a) { return this.__rc_make("createScript", TrustedScript, s, a); }
      createScriptURL(s, ...a) { return this.__rc_make("createScriptURL", TrustedScriptURL, s, a); }
    }
    Object.defineProperty(TrustedTypePolicy.prototype, "__rc_make", { value(m, C, s, a) {
      const f = this.__rc_rules && this.__rc_rules[m];
      if (typeof f !== "function") throw new TypeError("Policy " + this.__rc_name + "'s TrustedTypePolicyOptions." + m + " callback is missing.");
      const v = f(String(s), ...a);
      return new C(TT_KEY, v === undefined || v === null ? "" : String(v));
    } });
    const POLICIES = new Map();
    const EMPTY_HTML = new TrustedHTML(TT_KEY, ""), EMPTY_SCRIPT = new TrustedScript(TT_KEY, "");
    class TrustedTypePolicyFactory {
      constructor(key) { if (key !== TT_KEY) throw new TypeError("Illegal constructor."); }
      createPolicy(name, rules) {
        if (arguments.length < 1) throw new TypeError("TrustedTypePolicyFactory.createPolicy: At least 1 argument required, but only 0 passed");
        const p = new TrustedTypePolicy(TT_KEY, String(name), Object.assign({}, rules));
        if (String(name) === "default" && !POLICIES.has("default")) POLICIES.set("default", p);
        return p;
      }
      isHTML(v) { return v instanceof TrustedHTML; }
      isScript(v) { return v instanceof TrustedScript; }
      isScriptURL(v) { return v instanceof TrustedScriptURL; }
      get emptyHTML() { return EMPTY_HTML; }
      get emptyScript() { return EMPTY_SCRIPT; }
      getAttributeType() { return null; }
      getPropertyType() { return null; }
      get defaultPolicy() { return POLICIES.get("default") || null; }
    }
    Object.assign(extraInterfaces, { TrustedHTML, TrustedScript, TrustedScriptURL, TrustedTypePolicy, TrustedTypePolicyFactory });
    TRUSTED_TYPES = new TrustedTypePolicyFactory(TT_KEY);
  }
  extraInterfaces.NodeFilter = Object.assign(extraInterfaces.NodeFilter, { FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3, SHOW_ALL: 0xFFFFFFFF, SHOW_ELEMENT: 1, SHOW_TEXT: 4, SHOW_COMMENT: 128 });
  for (const n of Object.keys(extraInterfaces)) {
    if (!(n in G)) Object.defineProperty(G, n, { value: extraInterfaces[n], writable: true, configurable: true, enumerable: false });
  }
  // Window bars (always visible here) and the user-activation state.
  for (const n of ["locationbar", "menubar", "personalbar", "scrollbars", "statusbar", "toolbar"]) {
    const bar = Object.create(G.BarProp.prototype, { visible: { get() { return true; }, enumerable: true, configurable: true } });
    Object.defineProperty(G, n, { get() { return bar; }, set(v) {}, configurable: true, enumerable: true });
  }
  {
    const ua = Object.create(G.UserActivation.prototype);
    Object.defineProperties(ua, {
      hasBeenActive: { get() { return USER_ACTIVATION.has; }, enumerable: true, configurable: true },
      isActive: { get() { return performance.now() - USER_ACTIVATION.at < 5000; }, enumerable: true, configurable: true },
    });
    Object.defineProperty(navigator, "userActivation", { get() { return ua; }, enumerable: true, configurable: true });
  }

  // ---------------------------------------------------------------------
  // Install globals
  // ---------------------------------------------------------------------
  Object.setPrototypeOf(G, Window.prototype);
  // window.length: the number of child frames.
  Object.defineProperty(G, "length", { get() { return DOC.getElementsByTagName("iframe").length; }, set(v) {}, configurable: true, enumerable: true });
  DOC = document;
  const globals = {
    Window, Location, History, Navigator, Screen, Performance, Crypto,
    window: G, self: G, globalThis: G, frames: G, parent: windowOf(PARENT_WIN) || G, top: windowOf(TOP_WIN), opener: null, frameElement: null,
    document, location, history, navigator, screen, performance, crypto, CSS, console: consoleImpl,
    localStorage: storageProxy("local"), sessionStorage: storageProxy("session"),
    customElements, visualViewport: null, name: H.winName(), closed: false, status: "", origin: H.winOrigin(),
    ...EVENTS,
    EventTarget, Node, Element, HTMLElement, SVGElement, SVGSVGElement: SVGElement, Text, Comment, CharacterData, DocumentFragment, Document, HTMLDocument: Document, ShadowRoot, Attr, NamedNodeMap, NodeList, HTMLCollection: NodeList, DOMTokenList,
    DocumentType, CSSStyleDeclaration, CSSStyleSheet, DOMRect, DOMRectReadOnly: DOMRect, DOMException,
    HTMLAnchorElement, HTMLImageElement, HTMLScriptElement, HTMLLinkElement, HTMLStyleElement, HTMLTemplateElement, HTMLInputElement,
    HTMLTextAreaElement, HTMLButtonElement, HTMLSelectElement, HTMLOptionElement, HTMLFormElement, HTMLIFrameElement, HTMLCanvasElement,
    HTMLMediaElement, HTMLVideoElement, HTMLAudioElement, HTMLDialogElement, HTMLDetailsElement, HTMLBodyElement, HTMLHeadElement,
    HTMLHtmlElement, HTMLDivElement, HTMLSpanElement, HTMLParagraphElement, HTMLMetaElement, HTMLLabelElement, HTMLUListElement,
    HTMLOListElement, HTMLLIElement, HTMLTableElement, HTMLTableSectionElement, HTMLTableRowElement, HTMLTableCellElement, HTMLHeadingElement, HTMLPreElement,
    HTMLBRElement, HTMLHRElement, HTMLUnknownElement, HTMLSlotElement, HTMLTimeElement, HTMLPictureElement, HTMLSourceElement, HTMLObjectElement, HTMLEmbedElement, HTMLTitleElement,
    Image, Option, Audio,
    MutationObserver, IntersectionObserver, IntersectionObserverEntry, ResizeObserver, PerformanceObserver, PerformanceObserverEntryList, ValidityState, FileList, CryptoKey, SubtleCrypto,
    setTimeout, setInterval, clearTimeout, clearInterval: clearTimeout, requestAnimationFrame, cancelAnimationFrame,
    requestIdleCallback, cancelIdleCallback, IdleDeadline, queueMicrotask,
    fetch, Headers, Request, Response, XMLHttpRequest, WebSocket, AbortController, AbortSignal, FormData, Blob, File,
    URL, URLSearchParams, TextEncoder, TextDecoder, btoa, atob, Storage,
    DOMParser, XMLSerializer, DOMImplementation: Object,
    Animation, AnimationEffect, KeyframeEffect, matchMedia, getComputedStyle, getSelection, Selection, Range, StaticRange, AbstractRange, Worker, SharedWorker, BroadcastChannel, MessageChannel, MessagePort,
    structuredClone: v => structuredClone(v), FileReader,
    reportError, alert(m) { H.dialog(0, arguments.length ? String(m) : "", ""); }, confirm(m) { return H.dialog(1, arguments.length ? String(m) : "", "") !== null; }, prompt(m, v) { return H.dialog(2, arguments.length ? String(m) : "", v === undefined ? "" : String(v)); }, print() { if (H.dialog(1, "Save this page as a PDF, for printing?", "") === null) return; H.hookPrint(true); H.print(); H.hookPrint(false); }, open() { return null; }, close() {}, stop() {}, focus() {}, blur() {},
    Notification, ClipboardItem,
    postMessage(message, target, transfer) {
      const [o, t] = postArgs(arguments.length, target, transfer);
      const to = targetOrigin(o), p = packMessage(message, t);
      H.winPost(SELF_WIN, to, p.json, p.buffers, p.ports);
    },
    scrollTo(x, y) { if (typeof x === "object" && x) y = x.top; if (y !== undefined) H.scrollTo(+y || 0); ioSchedule(0); },
    scroll(x, y) { G.scrollTo(x, y); }, scrollBy(x, y) { if (typeof x === "object" && x) y = x.top; H.scrollTo(H.scroll()[1] + (+y || 0)); ioSchedule(0); },
    moveTo() {}, resizeTo() {},
  };
  for (const k of Object.keys(globals)) Object.defineProperty(G, k, { value: globals[k], writable: true, configurable: true, enumerable: false });
  Object.defineProperty(G, "innerWidth", { get: () => H.viewport()[0], configurable: true });
  Object.defineProperty(G, "innerHeight", { get: () => H.viewport()[1], configurable: true });
  Object.defineProperty(G, "outerWidth", { get: () => FAKE_SCREEN ? FAKE_SCREEN[0] : H.viewport()[0], configurable: true });
  Object.defineProperty(G, "outerHeight", { get: () => FAKE_SCREEN ? FAKE_SCREEN[1] - 40 : H.viewport()[1], configurable: true });
  Object.defineProperty(G, "devicePixelRatio", { get: () => H.dpr(), configurable: true });
  for (const k of ["scrollY", "pageYOffset"]) Object.defineProperty(G, k, { get: () => H.scroll()[1], configurable: true });
  for (const k of ["scrollX", "pageXOffset", "screenX", "screenY", "screenLeft", "screenTop"]) Object.defineProperty(G, k, { get: () => 0, configurable: true });
  Object.defineProperty(G, "indexedDB", { get() { return loadIdb().factory; }, configurable: true, enumerable: true });
  Object.defineProperty(G, "WebAssembly", { get: loadWasm, set(v) { Object.defineProperty(G, "WebAssembly", { value: v, writable: true, configurable: true, enumerable: false }); }, configurable: true, enumerable: false });
  Object.defineProperty(G, "crossOriginIsolated", { get: () => false, configurable: true, enumerable: true });
  Object.defineProperty(G, "isSecureContext", { get: () => /^https:|^about:|^file:|^wss:|^https?:\/\/(localhost|127\.0\.0\.1|\[::1\])(:|\/|$)/.test(H.url()), configurable: true, enumerable: true });
  // <track> elements get their members with the media layer.
  if (G.HTMLTrackElement) lazyMembers(G.HTMLTrackElement, ["track", "readyState", "kind", "src", "srclang", "label", "default"], []);
  for (const k of ["MediaSource", "SourceBuffer", "SourceBufferList", "TimeRanges", "MediaError", "TextTrack", "TextTrackList", "TextTrackCue", "TextTrackCueList", "VTTCue"]) {
    Object.defineProperty(G, k, {
      get() { return loadMedia()[k]; },
      set(v) { Object.defineProperty(G, k, { value: v, writable: true, configurable: true, enumerable: false }); },
      configurable: true, enumerable: false,
    });
  }
  if (!H.isWorker) for (const k of ["AudioBuffer", "AudioParam", "AudioParamMap", "AudioNode", "AudioDestinationNode", "GainNode", "DelayNode", "BiquadFilterNode", "IIRFilterNode", "PeriodicWave", "AudioScheduledSourceNode", "OscillatorNode", "ConstantSourceNode", "AudioBufferSourceNode", "PannerNode", "AudioListener", "StereoPannerNode", "ChannelSplitterNode", "ChannelMergerNode", "ConvolverNode", "DynamicsCompressorNode", "WaveShaperNode", "AnalyserNode", "MediaElementAudioSourceNode", "MediaStreamAudioSourceNode", "MediaStreamAudioDestinationNode", "ScriptProcessorNode", "AudioWorklet", "AudioWorkletNode", "BaseAudioContext", "AudioContext", "OfflineAudioContext"]) {
    Object.defineProperty(G, k, {
      get() { return loadAudio().ALL[k]; },
      set(v) { Object.defineProperty(G, k, { value: v, writable: true, configurable: true, enumerable: false }); },
      configurable: true, enumerable: false,
    });
  }
  for (const ev of ["load", "error", "resize", "scroll", "message", "popstate", "hashchange", "beforeunload", "unload", "pagehide", "pageshow", "focus", "blur", "online", "offline", "storage", "click", "keydown", "keyup"]) G["on" + ev] = null;
  // Built-ins look like built-ins: Function.prototype.toString reports
  // native code for the platform's own functions (they happen to be written
  // in JS here) and interface prototypes carry their names, so that
  // Object.prototype.toString gives "[object Navigator]" as in browsers.
  // WebIDL constants live on the interface object and on its prototype
  // (so `node.ELEMENT_NODE` works), read-only and non-configurable.
  const WEBIDL_CONSTANTS = {
    Node: { ELEMENT_NODE: 1, ATTRIBUTE_NODE: 2, TEXT_NODE: 3, CDATA_SECTION_NODE: 4, ENTITY_REFERENCE_NODE: 5, ENTITY_NODE: 6,
      PROCESSING_INSTRUCTION_NODE: 7, COMMENT_NODE: 8, DOCUMENT_NODE: 9, DOCUMENT_TYPE_NODE: 10, DOCUMENT_FRAGMENT_NODE: 11, NOTATION_NODE: 12,
      DOCUMENT_POSITION_DISCONNECTED: 1, DOCUMENT_POSITION_PRECEDING: 2, DOCUMENT_POSITION_FOLLOWING: 4, DOCUMENT_POSITION_CONTAINS: 8,
      DOCUMENT_POSITION_CONTAINED_BY: 16, DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC: 32 },
    Event: { NONE: 0, CAPTURING_PHASE: 1, AT_TARGET: 2, BUBBLING_PHASE: 3 },
    KeyboardEvent: { DOM_KEY_LOCATION_STANDARD: 0, DOM_KEY_LOCATION_LEFT: 1, DOM_KEY_LOCATION_RIGHT: 2, DOM_KEY_LOCATION_NUMPAD: 3 },
    XMLHttpRequest: { UNSENT: 0, OPENED: 1, HEADERS_RECEIVED: 2, LOADING: 3, DONE: 4 },
    FileReader: { EMPTY: 0, LOADING: 1, DONE: 2 },
    WebSocket: { CONNECTING: 0, OPEN: 1, CLOSING: 2, CLOSED: 3 },
    EventSource: { CONNECTING: 0, OPEN: 1, CLOSED: 2 },
    HTMLMediaElement: { NETWORK_EMPTY: 0, NETWORK_IDLE: 1, NETWORK_LOADING: 2, NETWORK_NO_SOURCE: 3,
      HAVE_NOTHING: 0, HAVE_METADATA: 1, HAVE_CURRENT_DATA: 2, HAVE_FUTURE_DATA: 3, HAVE_ENOUGH_DATA: 4 },
    MediaError: { MEDIA_ERR_ABORTED: 1, MEDIA_ERR_NETWORK: 2, MEDIA_ERR_DECODE: 3, MEDIA_ERR_SRC_NOT_SUPPORTED: 4 },
    Range: { START_TO_START: 0, START_TO_END: 1, END_TO_END: 2, END_TO_START: 3 },
    CSSRule: { STYLE_RULE: 1, CHARSET_RULE: 2, IMPORT_RULE: 3, MEDIA_RULE: 4, FONT_FACE_RULE: 5, PAGE_RULE: 6, KEYFRAMES_RULE: 7,
      KEYFRAME_RULE: 8, NAMESPACE_RULE: 10, COUNTER_STYLE_RULE: 11, SUPPORTS_RULE: 12, FONT_FEATURE_VALUES_RULE: 14 },
    DOMException: DOMEXCEPTION_CODES,
  };
  function defineWebIdlConstants() {
    for (const name in WEBIDL_CONSTANTS) {
      const I = G[name];
      if (typeof I !== "function") continue;
      for (const [k, v] of Object.entries(WEBIDL_CONSTANTS[name])) {
        for (const o of [I, I.prototype]) {
          if (!o) continue;
          try { Object.defineProperty(o, k, { value: v, writable: false, enumerable: true, configurable: false }); } catch (e) {}
        }
      }
    }
  }

  // ---------------------------------------------------------------------
  // Interface shapes. Pages (and anti-bot scripts) read arbitrary members of
  // DOM objects and enumerate prototypes; Firefox's members, in Firefox's
  // order and on Firefox's interfaces, are what they expect. The table lists
  // [name, parent, members] from Firefox's own prototypes; a member is
  // [name, kind (f method, g getter, gs accessor, v constant), default or
  // length, enumerable (absent means yes)]. Members we implement keep our
  // implementation; the rest reflect a content attribute (on elements) or
  // hold Firefox's default for a fresh object.
  const IFACE_TABLE = [["AbortController","",[["abort","f",0],["signal","g",["O","AbortSignal"]]],["Symbol(Symbol.toStringTag)"]],["EventTarget","",[["addEventListener","f",2],["removeEventListener","f",2],["dispatchEvent","f",1]],["Symbol(Symbol.toStringTag)"]],["AbortSignal","EventTarget",[["throwIfAborted","f",0],["aborted","g",false],["reason","g",["U"]],["onabort","gs",null]],["Symbol(Symbol.toStringTag)"]],["AbstractRange","",[["startContainer","g",["D"]],["startOffset","g",0],["endContainer","g",["D"]],["endOffset","g",0],["collapsed","g",true]],["Symbol(Symbol.toStringTag)"]],["AnimationTimeline","",[["currentTime","g",40.88],["duration","g",null]],["Symbol(Symbol.toStringTag)"]],["Node","EventTarget",[["getRootNode","f",0],["hasChildNodes","f",0],["insertBefore","f",2],["appendChild","f",1],["replaceChild","f",2],["removeChild","f",1],["normalize","f",0],["cloneNode","f",0],["isSameNode","f",1],["isEqualNode","f",1],["compareDocumentPosition","f",1],["contains","f",1],["lookupPrefix","f",1],["lookupNamespaceURI","f",1],["isDefaultNamespace","f",1],["nodeType","g",1],["nodeName","g","A"],["baseURI","g","http://127.0.0.1:8765/iface1.html"],["isConnected","g",false],["ownerDocument","g",["D"]],["parentNode","g",null],["parentElement","g",null],["childNodes","g",["O","NodeList"]],["firstChild","g",null],["lastChild","g",null],["previousSibling","g",null],["nextSibling","g",null],["nodeValue","gs",null],["textContent","gs",""],["ELEMENT_NODE","v",1],["ATTRIBUTE_NODE","v",2],["TEXT_NODE","v",3],["CDATA_SECTION_NODE","v",4],["ENTITY_REFERENCE_NODE","v",5],["ENTITY_NODE","v",6],["PROCESSING_INSTRUCTION_NODE","v",7],["COMMENT_NODE","v",8],["DOCUMENT_NODE","v",9],["DOCUMENT_TYPE_NODE","v",10],["DOCUMENT_FRAGMENT_NODE","v",11],["NOTATION_NODE","v",12],["DOCUMENT_POSITION_DISCONNECTED","v",1],["DOCUMENT_POSITION_PRECEDING","v",2],["DOCUMENT_POSITION_FOLLOWING","v",4],["DOCUMENT_POSITION_CONTAINS","v",8],["DOCUMENT_POSITION_CONTAINED_BY","v",16],["DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC","v",32]],["Symbol(Symbol.toStringTag)"]],["Attr","Node",[["localName","g","x"],["value","gs",""],["name","g","x"],["namespaceURI","g",null],["prefix","g",null],["specified","g",true],["ownerElement","g",null]],["Symbol(Symbol.toStringTag)"]],["BarProp","",[["visible","gs",true]],["Symbol(Symbol.toStringTag)"]],["Blob","",[["slice","f",0],["stream","f",0],["text","f",0],["arrayBuffer","f",0],["bytes","f",0],["size","g",0],["type","g",""]],["Symbol(Symbol.toStringTag)"]],["CSSStyleDeclaration","",[["item","f",1],["getPropertyValue","f",1],["getPropertyPriority","f",1],["setProperty","f",2],["removeProperty","f",1],["cssText","gs",""],["length","g",0],["parentRule","g",null]],["Symbol(Symbol.iterator)","Symbol(Symbol.toStringTag)"]],["CanvasGradient","",[["addColorStop","f",2]],["Symbol(Symbol.toStringTag)"]],["CanvasRenderingContext2D","",[["getContextAttributes","f",0],["drawImage","f",3],["beginPath","f",0],["fill","f",0],["stroke","f",0],["clip","f",0],["isPointInPath","f",2],["isPointInStroke","f",2],["createLinearGradient","f",4],["createRadialGradient","f",6],["createConicGradient","f",3],["createPattern","f",2],["createImageData","f",1],["getImageData","f",4],["putImageData","f",3],["setLineDash","f",1],["getLineDash","f",0],["closePath","f",0],["moveTo","f",2],["lineTo","f",2],["quadraticCurveTo","f",4],["bezierCurveTo","f",6],["arcTo","f",5],["rect","f",4],["roundRect","f",4],["arc","f",5],["ellipse","f",7],["clearRect","f",4],["fillRect","f",4],["strokeRect","f",4],["save","f",0],["restore","f",0],["reset","f",0],["isContextLost","f",0],["fillText","f",3],["strokeText","f",3],["measureText","f",1],["scale","f",2],["rotate","f",1],["translate","f",2],["transform","f",6],["getTransform","f",0],["setTransform","f",0],["resetTransform","f",0],["drawFocusIfNeeded","f",1],["canvas","g",["O","HTMLCanvasElement"]],["globalAlpha","gs",1],["globalCompositeOperation","gs","source-over"],["strokeStyle","gs","#000000"],["fillStyle","gs","#000000"],["filter","gs","none"],["imageSmoothingEnabled","gs",true],["lineWidth","gs",1],["lineCap","gs","butt"],["lineJoin","gs","miter"],["miterLimit","gs",10],["lineDashOffset","gs",0],["shadowOffsetX","gs",0],["shadowOffsetY","gs",0],["shadowBlur","gs",0],["shadowColor","gs","rgba(0, 0, 0, 0)"],["lang","gs","inherit"],["font","gs","10px sans-serif"],["textAlign","gs","start"],["textBaseline","gs","alphabetic"],["direction","gs","inherit"],["letterSpacing","gs","0px"],["fontKerning","gs","auto"],["fontStretch","gs","normal"],["fontVariantCaps","gs","normal"],["textRendering","gs","auto"],["wordSpacing","gs","0px"]],["Symbol(Symbol.toStringTag)"]],["CharacterData","Node",[["substringData","f",2],["appendData","f",1],["insertData","f",2],["deleteData","f",2],["replaceData","f",3],["before","f",0],["after","f",0],["replaceWith","f",0],["remove","f",0],["data","gs","x"],["length","g",1],["previousElementSibling","g",null],["nextElementSibling","g",null]],["Symbol(Symbol.unscopables)","Symbol(Symbol.toStringTag)"]],["Clipboard","EventTarget",[["read","f",0],["readText","f",0],["write","f",1],["writeText","f",1]],["Symbol(Symbol.toStringTag)"]],["Comment","CharacterData",[],["Symbol(Symbol.toStringTag)"]],["CredentialsContainer","",[["get","f",0],["create","f",0],["store","f",1],["preventSilentAccess","f",0]],["Symbol(Symbol.toStringTag)"]],["Crypto","",[["getRandomValues","f",1],["randomUUID","f",0],["subtle","g",["O","SubtleCrypto"]]],["Symbol(Symbol.toStringTag)"]],["CustomElementRegistry","",[["define","f",2],["get","f",1],["getName","f",1],["whenDefined","f",1],["upgrade","f",1],["initialize","f",1]],["Symbol(Symbol.toStringTag)"]],["DOMImplementation","",[["hasFeature","f",0],["createDocumentType","f",3],["createDocument","f",2],["createHTMLDocument","f",0]],["Symbol(Symbol.toStringTag)"]],["DOMMatrixReadOnly","",[["translate","f",0],["scale","f",0],["scaleNonUniform","f",0],["scale3d","f",0],["rotate","f",0],["rotateFromVector","f",0],["rotateAxisAngle","f",0],["skewX","f",0],["skewY","f",0],["multiply","f",0],["flipX","f",0],["flipY","f",0],["inverse","f",0],["transformPoint","f",0],["toFloat32Array","f",0],["toFloat64Array","f",0],["toJSON","f",0],["toString","f",0],["a","g",1],["b","g",0],["c","g",0],["d","g",1],["e","g",0],["f","g",0],["m11","g",1],["m12","g",0],["m13","g",0],["m14","g",0],["m21","g",0],["m22","g",1],["m23","g",0],["m24","g",0],["m31","g",0],["m32","g",0],["m33","g",1],["m34","g",0],["m41","g",0],["m42","g",0],["m43","g",0],["m44","g",1],["is2D","g",true],["isIdentity","g",true]],["Symbol(Symbol.toStringTag)"]],["DOMMatrix","DOMMatrixReadOnly",[["multiplySelf","f",0],["preMultiplySelf","f",0],["translateSelf","f",0],["scaleSelf","f",0],["scale3dSelf","f",0],["rotateSelf","f",0],["rotateFromVectorSelf","f",0],["rotateAxisAngleSelf","f",0],["skewXSelf","f",0],["skewYSelf","f",0],["invertSelf","f",0],["setMatrixValue","f",1],["a","gs",1],["b","gs",0],["c","gs",0],["d","gs",1],["e","gs",0],["f","gs",0],["m11","gs",1],["m12","gs",0],["m13","gs",0],["m14","gs",0],["m21","gs",0],["m22","gs",1],["m23","gs",0],["m24","gs",0],["m31","gs",0],["m32","gs",0],["m33","gs",1],["m34","gs",0],["m41","gs",0],["m42","gs",0],["m43","gs",0],["m44","gs",1]],["Symbol(Symbol.toStringTag)"]],["DOMParser","",[["parseFromString","f",2]],["Symbol(Symbol.toStringTag)"]],["DOMPointReadOnly","",[["matrixTransform","f",0],["toJSON","f",0],["x","g",0],["y","g",0],["z","g",0],["w","g",1]],["Symbol(Symbol.toStringTag)"]],["DOMPoint","DOMPointReadOnly",[["x","gs",0],["y","gs",0],["z","gs",0],["w","gs",1]],["Symbol(Symbol.toStringTag)"]],["DOMRectReadOnly","",[["toJSON","f",0],["x","g",8],["y","g",8],["width","g",1350],["height","g",23],["top","g",8],["right","g",1358],["bottom","g",31],["left","g",8]],["Symbol(Symbol.toStringTag)"]],["DOMRect","DOMRectReadOnly",[["x","gs",8],["y","gs",8],["width","gs",1350],["height","gs",23]],["Symbol(Symbol.toStringTag)"]],["DOMStringMap","",[],["Symbol(Symbol.toStringTag)"]],["DOMTokenList","",[["item","f",1],["contains","f",1],["add","f",0],["remove","f",0],["replace","f",2],["toggle","f",1],["supports","f",1],["keys","f",0],["values","f",0],["entries","f",0],["forEach","f",1],["toString","f",0],["length","g",0],["value","gs",""]],["Symbol(Symbol.iterator)","Symbol(Symbol.toStringTag)"]],["Document","Node",[["getElementsByTagName","f",1],["getElementsByTagNameNS","f",2],["getElementsByClassName","f",1],["createElement","f",1],["createElementNS","f",2],["createDocumentFragment","f",0],["createTextNode","f",1],["createComment","f",1],["createProcessingInstruction","f",2],["importNode","f",1],["adoptNode","f",1],["createEvent","f",1],["createRange","f",0],["createNodeIterator","f",1],["createTreeWalker","f",1],["createCDATASection","f",1],["createAttribute","f",1],["createAttributeNS","f",2],["getElementsByName","f",1],["open","f",0],["close","f",0],["write","f",0],["writeln","f",0],["hasFocus","f",0],["execCommand","f",1],["queryCommandEnabled","f",1],["queryCommandIndeterm","f",1],["queryCommandState","f",1],["queryCommandSupported","f",1],["queryCommandValue","f",1],["releaseCapture","f",0],["mozSetImageElement","f",2],["clear","f",0],["captureEvents","f",0],["releaseEvents","f",0],["exitFullscreen","f",0],["mozCancelFullScreen","f",0],["exitPictureInPicture","f",0],["exitPointerLock","f",0],["enableStyleSheetsForSet","f",1],["caretPositionFromPoint","f",2],["caretRangeFromPoint","f",0],["getSelection","f",0],["hasStorageAccess","f",0],["requestStorageAccess","f",0],["startViewTransition","f",0],["ariaNotify","f",1],["elementFromPoint","f",2],["elementsFromPoint","f",2],["getAnimations","f",0],["getElementById","f",1],["prepend","f",0],["append","f",0],["replaceChildren","f",0],["moveBefore","f",2],["querySelector","f",1],["querySelectorAll","f",1],["createExpression","f",1],["createNSResolver","f",1],["evaluate","f",2],["implementation","g",["O","DOMImplementation"]],["URL","g","http://127.0.0.1:8765/iface1.html"],["documentURI","g","http://127.0.0.1:8765/iface1.html"],["compatMode","g","CSS1Compat"],["characterSet","g","UTF-8"],["charset","g","UTF-8"],["inputEncoding","g","UTF-8"],["contentType","g","text/html"],["doctype","g",["O","DocumentType"]],["documentElement","g",["O","HTMLHtmlElement"]],["domain","gs","127.0.0.1"],["referrer","g",""],["cookie","gs",""],["lastModified","g","12/19/2026 12:38:20"],["readyState","g","loading"],["title","gs",""],["dir","gs",""],["body","gs",["O","HTMLBodyElement"]],["head","g",["O","HTMLHeadElement"]],["images","g",["O","HTMLCollection"]],["embeds","g",["O","HTMLCollection"]],["plugins","g",["O","HTMLCollection"]],["links","g",["O","HTMLCollection"]],["forms","g",["O","HTMLCollection"]],["scripts","g",["O","HTMLCollection"]],["defaultView","g",["W"]],["designMode","gs","off"],["onreadystatechange","gs",null],["currentScript","g",["O","HTMLScriptElement"]],["fgColor","gs",""],["linkColor","gs",""],["vlinkColor","gs",""],["alinkColor","gs",""],["bgColor","gs",""],["anchors","g",["O","HTMLCollection"]],["applets","g",["O","HTMLCollection"]],["all","g",["O","HTMLAllCollection"]],["fullscreen","gs",false],["mozFullScreen","g",false],["fullscreenEnabled","gs",true],["mozFullScreenEnabled","g",true],["onfullscreenchange","gs",null],["onfullscreenerror","gs",null],["pictureInPictureEnabled","g",true],["onpointerlockchange","gs",null],["onpointerlockerror","gs",null],["hidden","g",false],["visibilityState","g","visible"],["onvisibilitychange","gs",null],["selectedStyleSheetSet","gs",""],["lastStyleSheetSet","g",null],["preferredStyleSheetSet","g",""],["styleSheetSets","g",["O","DOMStringList"]],["scrollingElement","g",["O","HTMLHtmlElement"]],["timeline","g",["O","DocumentTimeline"]],["rootElement","g",null],["fragmentDirective","g",["O","FragmentDirective"]],["activeViewTransition","g",null],["activeElement","g",["O","HTMLBodyElement"]],["styleSheets","g",["O","StyleSheetList"]],["pointerLockElement","g",null],["fullscreenElement","gs",null],["mozFullScreenElement","g",null],["customElementRegistry","g",["O","CustomElementRegistry"]],["pictureInPictureElement","g",null],["adoptedStyleSheets","gs",["O","Array"]],["fonts","g",["O","FontFaceSet"]],["onabort","gs",null],["onblur","gs",null],["onfocus","gs",null],["oncancel","gs",null],["onauxclick","gs",null],["onbeforeinput","gs",null],["onbeforematch","gs",null],["onbeforetoggle","gs",null],["oncanplay","gs",null],["oncanplaythrough","gs",null],["onchange","gs",null],["onclick","gs",null],["onclose","gs",null],["oncontentvisibilityautostatechange","gs",null],["oncontextlost","gs",null],["oncontextmenu","gs",null],["oncommand","gs",null],["oncontextrestored","gs",null],["oncopy","gs",null],["oncuechange","gs",null],["oncut","gs",null],["ondblclick","gs",null],["ondrag","gs",null],["ondragend","gs",null],["ondragenter","gs",null],["ondragexit","gs",null],["ondragleave","gs",null],["ondragover","gs",null],["ondragstart","gs",null],["ondrop","gs",null],["ondurationchange","gs",null],["onemptied","gs",null],["onended","gs",null],["onformdata","gs",null],["oninput","gs",null],["oninvalid","gs",null],["onkeydown","gs",null],["onkeypress","gs",null],["onkeyup","gs",null],["onload","gs",null],["onloadeddata","gs",null],["onloadedmetadata","gs",null],["onloadstart","gs",null],["onmousedown","gs",null],["onmouseenter","gs",null],["onmouseleave","gs",null],["onmousemove","gs",null],["onmouseout","gs",null],["onmouseover","gs",null],["onmouseup","gs",null],["onwheel","gs",null],["onpaste","gs",null],["onpause","gs",null],["onplay","gs",null],["onplaying","gs",null],["onprogress","gs",null],["onratechange","gs",null],["onreset","gs",null],["onresize","gs",null],["onscroll","gs",null],["onscrollend","gs",null],["onsecuritypolicyviolation","gs",null],["onseeked","gs",null],["onseeking","gs",null],["onselect","gs",null],["onslotchange","gs",null],["onstalled","gs",null],["onsubmit","gs",null],["onsuspend","gs",null],["ontimeupdate","gs",null],["onvolumechange","gs",null],["onwaiting","gs",null],["onselectstart","gs",null],["onselectionchange","gs",null],["ontoggle","gs",null],["onpointercancel","gs",null],["onpointerdown","gs",null],["onpointerup","gs",null],["onpointermove","gs",null],["onpointerout","gs",null],["onpointerover","gs",null],["onpointerenter","gs",null],["onpointerleave","gs",null],["onpointerrawupdate","gs",null],["ongotpointercapture","gs",null],["onlostpointercapture","gs",null],["onmozfullscreenchange","gs",null],["onmozfullscreenerror","gs",null],["onanimationcancel","gs",null],["onanimationend","gs",null],["onanimationiteration","gs",null],["onanimationstart","gs",null],["ontransitioncancel","gs",null],["ontransitionend","gs",null],["ontransitionrun","gs",null],["ontransitionstart","gs",null],["onwebkitanimationend","gs",null],["onwebkitanimationiteration","gs",null],["onwebkitanimationstart","gs",null],["onwebkittransitionend","gs",null],["onerror","gs",null],["children","g",["O","HTMLCollection"]],["firstElementChild","g",["O","HTMLHtmlElement"]],["lastElementChild","g",["O","HTMLHtmlElement"]],["childElementCount","g",1]],["Symbol(Symbol.unscopables)","Symbol(Symbol.toStringTag)"]],["DocumentFragment","Node",[["getElementById","f",1],["prepend","f",0],["append","f",0],["replaceChildren","f",0],["moveBefore","f",2],["querySelector","f",1],["querySelectorAll","f",1],["children","g",["O","HTMLCollection"]],["firstElementChild","g",null],["lastElementChild","g",null],["childElementCount","g",0]],["Symbol(Symbol.unscopables)","Symbol(Symbol.toStringTag)"]],["DocumentTimeline","AnimationTimeline",[],["Symbol(Symbol.toStringTag)"]],["Element","Node",[["getAttributeNames","f",0],["getAttribute","f",1],["getAttributeNS","f",2],["toggleAttribute","f",1],["setAttribute","f",2],["setAttributeNS","f",3],["removeAttribute","f",1],["removeAttributeNS","f",2],["hasAttribute","f",1],["hasAttributeNS","f",2],["hasAttributes","f",0],["closest","f",1],["matches","f",1],["webkitMatchesSelector","f",1],["getElementsByTagName","f",1],["getElementsByTagNameNS","f",2],["getElementsByClassName","f",1],["insertAdjacentElement","f",2],["insertAdjacentText","f",2],["mozMatchesSelector","f",1],["setPointerCapture","f",1],["releasePointerCapture","f",1],["hasPointerCapture","f",1],["setCapture","f",0],["releaseCapture","f",0],["getAttributeNode","f",1],["setAttributeNode","f",1],["removeAttributeNode","f",1],["getAttributeNodeNS","f",2],["setAttributeNodeNS","f",1],["getClientRects","f",0],["getBoundingClientRect","f",0],["checkVisibility","f",0],["scrollIntoView","f",0],["scroll","f",0],["scrollTo","f",0],["scrollBy","f",0],["insertAdjacentHTML","f",2],["attachShadow","f",1],["requestFullscreen","f",0],["mozRequestFullScreen","f",0],["requestPointerLock","f",0],["setHTML","f",1],["setHTMLUnsafe","f",1],["getHTML","f",0],["computedStyleMap","f",0],["ariaNotify","f",1],["animate","f",1],["getAnimations","f",0],["before","f",0],["after","f",0],["replaceWith","f",0],["remove","f",0],["prepend","f",0],["append","f",0],["replaceChildren","f",0],["moveBefore","f",2],["querySelector","f",1],["querySelectorAll","f",1],["namespaceURI","g","http://www.w3.org/1999/xhtml"],["prefix","g",null],["localName","g","a"],["tagName","g","A"],["id","gs",""],["className","gs",""],["classList","gs",["O","DOMTokenList"]],["part","gs",["O","DOMTokenList"]],["attributes","g",["O","NamedNodeMap"]],["scrollTop","gs",0],["scrollLeft","gs",0],["scrollWidth","g",0],["scrollHeight","g",0],["clientTop","g",0],["clientLeft","g",0],["clientWidth","g",0],["clientHeight","g",0],["scrollTopMax","g",0],["scrollLeftMax","g",0],["currentCSSZoom","g",1],["innerHTML","gs",""],["outerHTML","gs","<a></a>"],["shadowRoot","g",null],["assignedSlot","g",null],["slot","gs",""],["customElementRegistry","g",["O","CustomElementRegistry"]],["onfullscreenchange","gs",null],["onfullscreenerror","gs",null],["ariaActiveDescendantElement","gs",null],["role","gs",null],["ariaAtomic","gs",null],["ariaAutoComplete","gs",null],["ariaBrailleLabel","gs",null],["ariaBrailleRoleDescription","gs",null],["ariaBusy","gs",null],["ariaChecked","gs",null],["ariaColCount","gs",null],["ariaColIndex","gs",null],["ariaColIndexText","gs",null],["ariaColSpan","gs",null],["ariaControlsElements","gs",null],["ariaCurrent","gs",null],["ariaDescribedByElements","gs",null],["ariaDescription","gs",null],["ariaDetailsElements","gs",null],["ariaDisabled","gs",null],["ariaErrorMessageElements","gs",null],["ariaExpanded","gs",null],["ariaFlowToElements","gs",null],["ariaHasPopup","gs",null],["ariaHidden","gs",null],["ariaInvalid","gs",null],["ariaKeyShortcuts","gs",null],["ariaLabel","gs",null],["ariaLabelledByElements","gs",null],["ariaLevel","gs",null],["ariaLive","gs",null],["ariaModal","gs",null],["ariaMultiLine","gs",null],["ariaMultiSelectable","gs",null],["ariaOrientation","gs",null],["ariaOwnsElements","gs",null],["ariaPlaceholder","gs",null],["ariaPosInSet","gs",null],["ariaPressed","gs",null],["ariaReadOnly","gs",null],["ariaRelevant","gs",null],["ariaRequired","gs",null],["ariaRoleDescription","gs",null],["ariaRowCount","gs",null],["ariaRowIndex","gs",null],["ariaRowIndexText","gs",null],["ariaRowSpan","gs",null],["ariaSelected","gs",null],["ariaSetSize","gs",null],["ariaSort","gs",null],["ariaValueMax","gs",null],["ariaValueMin","gs",null],["ariaValueNow","gs",null],["ariaValueText","gs",null],["previousElementSibling","g",null],["nextElementSibling","g",null],["children","g",["O","HTMLCollection"]],["firstElementChild","g",null],["lastElementChild","g",null],["childElementCount","g",0]],["Symbol(Symbol.unscopables)","Symbol(Symbol.toStringTag)"]],["FontFaceSet","EventTarget",[["add","f",1],["has","f",1],["delete","f",1],["clear","f",0],["entries","f",0],["values","f",0],["forEach","f",1],["load","f",1],["check","f",1],["size","g",0],["onloading","gs",null],["onloadingdone","gs",null],["onloadingerror","gs",null],["ready","g",["O","Promise"]],["status","g","loaded"],["keys","f",0]],["Symbol(Symbol.toStringTag)","Symbol(Symbol.iterator)"]],["FormData","",[["append","f",2],["delete","f",1],["get","f",1],["getAll","f",1],["has","f",1],["set","f",2],["entries","f",0],["keys","f",0],["values","f",0],["forEach","f",1]],["Symbol(Symbol.toStringTag)","Symbol(Symbol.iterator)"]],["Geolocation","",[["getCurrentPosition","f",1],["watchPosition","f",1],["clearWatch","f",1]],["Symbol(Symbol.toStringTag)"]],["HTMLElement","Element",[["click","f",0],["attachInternals","f",0],["showPopover","f",0],["hidePopover","f",0],["togglePopover","f",0],["focus","f",0],["blur","f",0],["title","gs",""],["lang","gs",""],["translate","gs",true],["dir","gs",""],["innerText","gs",""],["outerText","gs",""],["hidden","gs",false],["inert","gs",false],["accessKey","gs",""],["accessKeyLabel","g",""],["draggable","gs",false],["contentEditable","gs","inherit"],["isContentEditable","g",false],["popover","gs",null],["spellcheck","gs",false],["inputMode","gs",""],["enterKeyHint","gs",""],["autocapitalize","gs",""],["autocorrect","gs",true],["nonce","gs",""],["headingOffset","gs",0],["headingReset","gs",false],["style","gs",["O","CSSStyleProperties"]],["attributeStyleMap","g",["O","StylePropertyMap"]],["offsetParent","g",null],["offsetTop","g",0],["offsetLeft","g",0],["offsetWidth","g",0],["offsetHeight","g",0],["onabort","gs",null],["onblur","gs",null],["onfocus","gs",null],["oncancel","gs",null],["onauxclick","gs",null],["onbeforeinput","gs",null],["onbeforematch","gs",null],["onbeforetoggle","gs",null],["oncanplay","gs",null],["oncanplaythrough","gs",null],["onchange","gs",null],["onclick","gs",null],["onclose","gs",null],["oncontentvisibilityautostatechange","gs",null],["oncontextlost","gs",null],["oncontextmenu","gs",null],["oncommand","gs",null],["oncontextrestored","gs",null],["oncopy","gs",null],["oncuechange","gs",null],["oncut","gs",null],["ondblclick","gs",null],["ondrag","gs",null],["ondragend","gs",null],["ondragenter","gs",null],["ondragexit","gs",null],["ondragleave","gs",null],["ondragover","gs",null],["ondragstart","gs",null],["ondrop","gs",null],["ondurationchange","gs",null],["onemptied","gs",null],["onended","gs",null],["onformdata","gs",null],["oninput","gs",null],["oninvalid","gs",null],["onkeydown","gs",null],["onkeypress","gs",null],["onkeyup","gs",null],["onload","gs",null],["onloadeddata","gs",null],["onloadedmetadata","gs",null],["onloadstart","gs",null],["onmousedown","gs",null],["onmouseenter","gs",null],["onmouseleave","gs",null],["onmousemove","gs",null],["onmouseout","gs",null],["onmouseover","gs",null],["onmouseup","gs",null],["onwheel","gs",null],["onpaste","gs",null],["onpause","gs",null],["onplay","gs",null],["onplaying","gs",null],["onprogress","gs",null],["onratechange","gs",null],["onreset","gs",null],["onresize","gs",null],["onscroll","gs",null],["onscrollend","gs",null],["onsecuritypolicyviolation","gs",null],["onseeked","gs",null],["onseeking","gs",null],["onselect","gs",null],["onslotchange","gs",null],["onstalled","gs",null],["onsubmit","gs",null],["onsuspend","gs",null],["ontimeupdate","gs",null],["onvolumechange","gs",null],["onwaiting","gs",null],["onselectstart","gs",null],["onselectionchange","gs",null],["ontoggle","gs",null],["onpointercancel","gs",null],["onpointerdown","gs",null],["onpointerup","gs",null],["onpointermove","gs",null],["onpointerout","gs",null],["onpointerover","gs",null],["onpointerenter","gs",null],["onpointerleave","gs",null],["onpointerrawupdate","gs",null],["ongotpointercapture","gs",null],["onlostpointercapture","gs",null],["onmozfullscreenchange","gs",null],["onmozfullscreenerror","gs",null],["onanimationcancel","gs",null],["onanimationend","gs",null],["onanimationiteration","gs",null],["onanimationstart","gs",null],["ontransitioncancel","gs",null],["ontransitionend","gs",null],["ontransitionrun","gs",null],["ontransitionstart","gs",null],["onwebkitanimationend","gs",null],["onwebkitanimationiteration","gs",null],["onwebkitanimationstart","gs",null],["onwebkittransitionend","gs",null],["dataset","g",["O","DOMStringMap"]],["autofocus","gs",false],["tabIndex","gs",-1],["onerror","gs",null]],["Symbol(Symbol.toStringTag)"]],["HTMLAnchorElement","HTMLElement",[["toString","f",0],["download","gs",""],["ping","gs",""],["rel","gs",""],["referrerPolicy","gs",""],["relList","gs",["O","DOMTokenList"]],["text","gs",""],["coords","gs",""],["charset","gs",""],["name","gs",""],["rev","gs",""],["shape","gs",""],["href","gs",""],["target","gs",""],["origin","g",""],["protocol","gs",":"],["username","gs",""],["password","gs",""],["host","gs",""],["hostname","gs",""],["port","gs",""],["pathname","gs",""],["search","gs",""],["hash","gs",""],["hreflang","gs",""],["type","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLAreaElement","HTMLElement",[["toString","f",0],["alt","gs",""],["coords","gs",""],["shape","gs",""],["download","gs",""],["ping","gs",""],["rel","gs",""],["referrerPolicy","gs",""],["relList","gs",["O","DOMTokenList"]],["noHref","gs",false],["href","gs",""],["target","gs",""],["origin","g",""],["protocol","gs",":"],["username","gs",""],["password","gs",""],["host","gs",""],["hostname","gs",""],["port","gs",""],["pathname","gs",""],["search","gs",""],["hash","gs",""],["hreflang","gs",""],["type","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLMediaElement","HTMLElement",[["load","f",0],["canPlayType","f",1],["fastSeek","f",1],["play","f",0],["pause","f",0],["addTextTrack","f",1],["mozGetMetadata","f",0],["setMediaKeys","f",1],["setSinkId","f",1],["captureStream","f",0],["mozCaptureStream","f",0],["mozCaptureStreamUntilEnded","f",0],["error","g",null],["src","gs",""],["currentSrc","g",""],["crossOrigin","gs",null],["networkState","g",0],["preload","gs","auto"],["buffered","g",["O","TimeRanges"]],["readyState","g",0],["seeking","g",false],["currentTime","gs",0],["duration","g",["NaN"]],["paused","g",true],["defaultPlaybackRate","gs",1],["playbackRate","gs",1],["played","g",["O","TimeRanges"]],["seekable","g",["O","TimeRanges"]],["ended","g",false],["autoplay","gs",false],["loop","gs",false],["controls","gs",false],["volume","gs",1],["muted","gs",false],["defaultMuted","gs",false],["textTracks","g",["O","TextTrackList"]],["srcObject","gs",null],["preservesPitch","gs",true],["mozFragmentEnd","g",["NaN"]],["mediaKeys","g",null],["onencrypted","gs",null],["onwaitingforkey","gs",null],["sinkId","g",""],["mozAudioCaptured","g",false],["NETWORK_EMPTY","v",0],["NETWORK_IDLE","v",1],["NETWORK_LOADING","v",2],["NETWORK_NO_SOURCE","v",3],["HAVE_NOTHING","v",0],["HAVE_METADATA","v",1],["HAVE_CURRENT_DATA","v",2],["HAVE_FUTURE_DATA","v",3],["HAVE_ENOUGH_DATA","v",4]],["Symbol(Symbol.toStringTag)"]],["HTMLAudioElement","HTMLMediaElement",[],["Symbol(Symbol.toStringTag)"]],["HTMLBRElement","HTMLElement",[["clear","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLBaseElement","HTMLElement",[["href","gs","http://127.0.0.1:8765/iface1.html"],["target","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLBodyElement","HTMLElement",[["text","gs",""],["link","gs",""],["vLink","gs",""],["aLink","gs",""],["bgColor","gs",""],["background","gs",""],["onafterprint","gs",null],["onbeforeprint","gs",null],["onbeforeunload","gs",null],["onhashchange","gs",null],["onlanguagechange","gs",null],["onmessage","gs",null],["onmessageerror","gs",null],["onoffline","gs",null],["ononline","gs",null],["onpagehide","gs",null],["onpagereveal","gs",null],["onpageshow","gs",null],["onpageswap","gs",null],["onpopstate","gs",null],["onrejectionhandled","gs",null],["onstorage","gs",null],["onunhandledrejection","gs",null],["onunload","gs",null],["ongamepadconnected","gs",null],["ongamepaddisconnected","gs",null]],["Symbol(Symbol.toStringTag)"]],["HTMLButtonElement","HTMLElement",[["checkValidity","f",0],["reportValidity","f",0],["setCustomValidity","f",1],["disabled","gs",false],["form","g",null],["formAction","gs","http://127.0.0.1:8765/iface1.html"],["formEnctype","gs",""],["formMethod","gs",""],["formNoValidate","gs",false],["formTarget","gs",""],["name","gs",""],["type","gs","submit"],["value","gs",""],["willValidate","g",true],["validity","g",["O","ValidityState"]],["validationMessage","g",""],["labels","g",["O","NodeList"]],["commandForElement","gs",null],["command","gs",""],["popoverTargetElement","gs",null],["popoverTargetAction","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLCanvasElement","HTMLElement",[["getContext","f",1],["toDataURL","f",0],["toBlob","f",1],["captureStream","f",0],["transferControlToOffscreen","f",0],["width","gs",300],["height","gs",150],["mozOpaque","gs",false],["mozPrintCallback","gs",null]],["Symbol(Symbol.toStringTag)"]],["HTMLCollection","",[["item","f",1],["namedItem","f",1],["length","g",5]],["Symbol(Symbol.iterator)","Symbol(Symbol.toStringTag)"]],["HTMLDListElement","HTMLElement",[["compact","gs",false]],["Symbol(Symbol.toStringTag)"]],["HTMLDataElement","HTMLElement",[["value","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLDataListElement","HTMLElement",[["options","g",["O","HTMLCollection"]]],["Symbol(Symbol.toStringTag)"]],["HTMLDetailsElement","HTMLElement",[["name","gs",""],["open","gs",false]],["Symbol(Symbol.toStringTag)"]],["HTMLDialogElement","HTMLElement",[["show","f",0],["showModal","f",0],["close","f",0],["requestClose","f",0],["closedBy","gs","none"],["open","gs",false],["returnValue","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLDirectoryElement","HTMLElement",[["compact","gs",false]],["Symbol(Symbol.toStringTag)"]],["HTMLDivElement","HTMLElement",[["align","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLDocument","Document",[],["Symbol(Symbol.toStringTag)"]],["HTMLEmbedElement","HTMLElement",[["getSVGDocument","f",0],["src","gs",""],["type","gs",""],["width","gs",""],["height","gs",""],["align","gs",""],["name","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLFieldSetElement","HTMLElement",[["checkValidity","f",0],["reportValidity","f",0],["setCustomValidity","f",1],["disabled","gs",false],["form","g",null],["name","gs",""],["type","g","fieldset"],["elements","g",["O","HTMLCollection"]],["willValidate","g",false],["validity","g",["O","ValidityState"]],["validationMessage","g",""]],["Symbol(Symbol.toStringTag)"]],["HTMLFontElement","HTMLElement",[["color","gs",""],["face","gs",""],["size","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLFormControlsCollection","HTMLCollection",[["namedItem","f",1]],["Symbol(Symbol.iterator)","Symbol(Symbol.toStringTag)"]],["HTMLFormElement","HTMLElement",[["submit","f",0],["requestSubmit","f",0],["reset","f",0],["checkValidity","f",0],["reportValidity","f",0],["acceptCharset","gs",""],["action","gs","http://127.0.0.1:8765/iface1.html"],["autocomplete","gs","on"],["enctype","gs","application/x-www-form-urlencoded"],["encoding","gs","application/x-www-form-urlencoded"],["method","gs","get"],["name","gs",""],["noValidate","gs",false],["target","gs",""],["rel","gs",""],["relList","gs",["O","DOMTokenList"]],["elements","g",["O","HTMLFormControlsCollection"]],["length","g",0]],["Symbol(Symbol.iterator)","Symbol(Symbol.toStringTag)"]],["HTMLFrameElement","HTMLElement",[["name","gs",""],["scrolling","gs",""],["src","gs",""],["frameBorder","gs",""],["longDesc","gs",""],["noResize","gs",false],["contentDocument","g",null],["contentWindow","g",null],["marginHeight","gs",""],["marginWidth","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLFrameSetElement","HTMLElement",[["cols","gs",""],["rows","gs",""],["onafterprint","gs",null],["onbeforeprint","gs",null],["onbeforeunload","gs",null],["onhashchange","gs",null],["onlanguagechange","gs",null],["onmessage","gs",null],["onmessageerror","gs",null],["onoffline","gs",null],["ononline","gs",null],["onpagehide","gs",null],["onpagereveal","gs",null],["onpageshow","gs",null],["onpageswap","gs",null],["onpopstate","gs",null],["onrejectionhandled","gs",null],["onstorage","gs",null],["onunhandledrejection","gs",null],["onunload","gs",null],["ongamepadconnected","gs",null],["ongamepaddisconnected","gs",null]],["Symbol(Symbol.toStringTag)"]],["HTMLHRElement","HTMLElement",[["align","gs",""],["color","gs",""],["noShade","gs",false],["size","gs",""],["width","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLHeadElement","HTMLElement",[],["Symbol(Symbol.toStringTag)"]],["HTMLHeadingElement","HTMLElement",[["align","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLHtmlElement","HTMLElement",[["version","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLIFrameElement","HTMLElement",[["getSVGDocument","f",0],["src","gs",""],["srcdoc","gs",""],["name","gs",""],["sandbox","gs",["O","DOMTokenList"]],["allowFullscreen","gs",false],["width","gs",""],["height","gs",""],["referrerPolicy","gs",""],["loading","gs","eager"],["contentDocument","g",null],["contentWindow","g",null],["align","gs",""],["scrolling","gs",""],["frameBorder","gs",""],["longDesc","gs",""],["marginHeight","gs",""],["marginWidth","gs",""],["allow","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLImageElement","HTMLElement",[["decode","f",0],["alt","gs",""],["src","gs",""],["srcset","gs",""],["crossOrigin","gs",null],["useMap","gs",""],["referrerPolicy","gs",""],["isMap","gs",false],["width","gs",0],["height","gs",0],["decoding","gs","auto"],["loading","gs","eager"],["fetchPriority","gs","auto"],["naturalWidth","g",0],["naturalHeight","g",0],["complete","g",true],["name","gs",""],["align","gs",""],["hspace","gs",0],["vspace","gs",0],["longDesc","gs",""],["border","gs",""],["sizes","gs",""],["currentSrc","g",""],["lowsrc","gs",""],["x","g",0],["y","g",0]],["Symbol(Symbol.toStringTag)"]],["HTMLInputElement","HTMLElement",[["stepUp","f",0],["stepDown","f",0],["checkValidity","f",0],["reportValidity","f",0],["setCustomValidity","f",1],["select","f",0],["setRangeText","f",1],["setSelectionRange","f",2],["showPicker","f",0],["accept","gs",""],["alt","gs",""],["autocomplete","gs",""],["defaultChecked","gs",false],["checked","gs",false],["colorSpace","gs","limited-srgb"],["dirName","gs",""],["disabled","gs",false],["form","g",null],["files","gs",null],["formAction","gs","http://127.0.0.1:8765/iface1.html"],["formEnctype","gs",""],["formMethod","gs",""],["formNoValidate","gs",false],["formTarget","gs",""],["height","gs",0],["indeterminate","gs",false],["list","g",null],["max","gs",""],["maxLength","gs",-1],["min","gs",""],["minLength","gs",-1],["multiple","gs",false],["name","gs",""],["pattern","gs",""],["placeholder","gs",""],["readOnly","gs",false],["required","gs",false],["size","gs",20],["src","gs",""],["step","gs",""],["type","gs","text"],["defaultValue","gs",""],["value","gs",""],["valueAsDate","gs",null],["valueAsNumber","gs",["NaN"]],["width","gs",0],["willValidate","g",true],["validity","g",["O","ValidityState"]],["validationMessage","g",""],["labels","g",["O","NodeList"]],["selectionStart","gs",0],["selectionEnd","gs",0],["selectionDirection","gs","forward"],["align","gs",""],["useMap","gs",""],["textLength","g",0],["webkitEntries","g",["O","Array"]],["webkitdirectory","gs",false],["popoverTargetElement","gs",null],["popoverTargetAction","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLLIElement","HTMLElement",[["value","gs",0],["type","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLLabelElement","HTMLElement",[["form","g",null],["htmlFor","gs",""],["control","g",null]],["Symbol(Symbol.toStringTag)"]],["HTMLLegendElement","HTMLElement",[["form","g",null],["align","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLLinkElement","HTMLElement",[["disabled","gs",false],["href","gs",""],["crossOrigin","gs",null],["rel","gs",""],["relList","gs",["O","DOMTokenList"]],["media","gs",""],["hreflang","gs",""],["type","gs",""],["referrerPolicy","gs",""],["sizes","gs",["O","DOMTokenList"]],["imageSrcset","gs",""],["imageSizes","gs",""],["blocking","gs",["O","DOMTokenList"]],["fetchPriority","gs","auto"],["charset","gs",""],["rev","gs",""],["target","gs",""],["integrity","gs",""],["as","gs",""],["sheet","g",null]],["Symbol(Symbol.toStringTag)"]],["HTMLMapElement","HTMLElement",[["name","gs",""],["areas","g",["O","HTMLCollection"]]],["Symbol(Symbol.toStringTag)"]],["HTMLMarqueeElement","HTMLElement",[["start","f",0],["stop","f",0],["behavior","gs","scroll"],["bgColor","gs",""],["direction","gs","left"],["height","gs",""],["hspace","gs",0],["loop","gs",-1],["scrollAmount","gs",6],["scrollDelay","gs",85],["trueSpeed","gs",false],["vspace","gs",0],["width","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLMenuElement","HTMLElement",[["compact","gs",false]],["Symbol(Symbol.toStringTag)"]],["HTMLMetaElement","HTMLElement",[["name","gs",""],["httpEquiv","gs",""],["content","gs",""],["media","gs",""],["scheme","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLMeterElement","HTMLElement",[["value","gs",0],["min","gs",0],["max","gs",1],["low","gs",0],["high","gs",1],["optimum","gs",0.5],["labels","g",["O","NodeList"]]],["Symbol(Symbol.toStringTag)"]],["HTMLModElement","HTMLElement",[["cite","gs",""],["dateTime","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLOListElement","HTMLElement",[["reversed","gs",false],["start","gs",1],["type","gs",""],["compact","gs",false]],["Symbol(Symbol.toStringTag)"]],["HTMLObjectElement","HTMLElement",[["checkValidity","f",0],["reportValidity","f",0],["setCustomValidity","f",1],["getSVGDocument","f",0],["data","gs",""],["type","gs",""],["name","gs",""],["useMap","gs",""],["form","g",null],["width","gs",""],["height","gs",""],["contentDocument","g",null],["contentWindow","g",null],["willValidate","g",false],["validity","g",["O","ValidityState"]],["validationMessage","g",""],["align","gs",""],["archive","gs",""],["code","gs",""],["declare","gs",false],["hspace","gs",0],["standby","gs",""],["vspace","gs",0],["codeBase","gs",""],["codeType","gs",""],["border","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLOptGroupElement","HTMLElement",[["disabled","gs",false],["label","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLOptionElement","HTMLElement",[["disabled","gs",false],["form","g",null],["label","gs",""],["defaultSelected","gs",false],["selected","gs",false],["value","gs",""],["text","gs",""],["index","g",0]],["Symbol(Symbol.toStringTag)"]],["HTMLOptionsCollection","HTMLCollection",[["add","f",1],["remove","f",1],["length","gs",0],["selectedIndex","gs",-1]],["Symbol(Symbol.iterator)","Symbol(Symbol.toStringTag)"]],["HTMLOutputElement","HTMLElement",[["checkValidity","f",0],["reportValidity","f",0],["setCustomValidity","f",1],["htmlFor","gs",["O","DOMTokenList"]],["form","g",null],["name","gs",""],["type","g","output"],["defaultValue","gs",""],["value","gs",""],["willValidate","g",false],["validity","g",["O","ValidityState"]],["validationMessage","g",""],["labels","g",["O","NodeList"]]],["Symbol(Symbol.toStringTag)"]],["HTMLParagraphElement","HTMLElement",[["align","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLParamElement","HTMLElement",[["name","gs",""],["value","gs",""],["type","gs",""],["valueType","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLPictureElement","HTMLElement",[],["Symbol(Symbol.toStringTag)"]],["HTMLPreElement","HTMLElement",[["width","gs",0]],["Symbol(Symbol.toStringTag)"]],["HTMLProgressElement","HTMLElement",[["value","gs",0],["max","gs",1],["position","g",-1],["labels","g",["O","NodeList"]]],["Symbol(Symbol.toStringTag)"]],["HTMLQuoteElement","HTMLElement",[["cite","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLScriptElement","HTMLElement",[["src","gs",""],["type","gs",""],["noModule","gs",false],["charset","gs",""],["async","gs",true],["defer","gs",false],["crossOrigin","gs",null],["referrerPolicy","gs",""],["text","gs",""],["blocking","gs",["O","DOMTokenList"]],["fetchPriority","gs","auto"],["event","gs",""],["htmlFor","gs",""],["integrity","gs",""],["innerText","gs",""],["textContent","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLSelectElement","HTMLElement",[["item","f",1],["namedItem","f",1],["add","f",1],["remove","f",0],["checkValidity","f",0],["reportValidity","f",0],["setCustomValidity","f",1],["showPicker","f",0],["autocomplete","gs",""],["disabled","gs",false],["form","g",null],["multiple","gs",false],["name","gs",""],["required","gs",false],["size","gs",0],["type","g","select-one"],["options","g",["O","HTMLOptionsCollection"]],["length","gs",0],["selectedOptions","g",["O","HTMLCollection"]],["selectedIndex","gs",-1],["value","gs",""],["willValidate","g",true],["validity","g",["O","ValidityState"]],["validationMessage","g",""],["labels","g",["O","NodeList"]]],["Symbol(Symbol.iterator)","Symbol(Symbol.toStringTag)"]],["HTMLSlotElement","HTMLElement",[["assignedNodes","f",0],["assignedElements","f",0],["assign","f",0],["name","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLSourceElement","HTMLElement",[["src","gs",""],["type","gs",""],["srcset","gs",""],["sizes","gs",""],["media","gs",""],["width","gs",0],["height","gs",0]],["Symbol(Symbol.toStringTag)"]],["HTMLSpanElement","HTMLElement",[],["Symbol(Symbol.toStringTag)"]],["HTMLStyleElement","HTMLElement",[["disabled","gs",false],["media","gs",""],["type","gs",""],["blocking","gs",["O","DOMTokenList"]],["sheet","g",null]],["Symbol(Symbol.toStringTag)"]],["HTMLTableCaptionElement","HTMLElement",[["align","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLTableCellElement","HTMLElement",[["colSpan","gs",1],["rowSpan","gs",1],["headers","gs",""],["cellIndex","g",-1],["abbr","gs",""],["scope","gs",""],["align","gs",""],["axis","gs",""],["height","gs",""],["width","gs",""],["ch","gs",""],["chOff","gs",""],["noWrap","gs",false],["vAlign","gs",""],["bgColor","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLTableColElement","HTMLElement",[["span","gs",1],["align","gs",""],["ch","gs",""],["chOff","gs",""],["vAlign","gs",""],["width","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLTableElement","HTMLElement",[["createCaption","f",0],["deleteCaption","f",0],["createTHead","f",0],["deleteTHead","f",0],["createTFoot","f",0],["deleteTFoot","f",0],["createTBody","f",0],["insertRow","f",0],["deleteRow","f",1],["caption","gs",null],["tHead","gs",null],["tFoot","gs",null],["tBodies","g",["O","HTMLCollection"]],["rows","g",["O","HTMLCollection"]],["align","gs",""],["border","gs",""],["frame","gs",""],["rules","gs",""],["summary","gs",""],["width","gs",""],["bgColor","gs",""],["cellPadding","gs",""],["cellSpacing","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLTableRowElement","HTMLElement",[["insertCell","f",0],["deleteCell","f",1],["rowIndex","g",-1],["sectionRowIndex","g",-1],["cells","g",["O","HTMLCollection"]],["align","gs",""],["ch","gs",""],["chOff","gs",""],["vAlign","gs",""],["bgColor","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLTableSectionElement","HTMLElement",[["insertRow","f",0],["deleteRow","f",1],["rows","g",["O","HTMLCollection"]],["align","gs",""],["ch","gs",""],["chOff","gs",""],["vAlign","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLTemplateElement","HTMLElement",[["content","g",["O","DocumentFragment"]],["shadowRootMode","gs",""],["shadowRootDelegatesFocus","gs",false],["shadowRootClonable","gs",false],["shadowRootSerializable","gs",false],["shadowRootSlotAssignment","gs","named"],["shadowRootCustomElementRegistry","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLTextAreaElement","HTMLElement",[["checkValidity","f",0],["reportValidity","f",0],["setCustomValidity","f",1],["select","f",0],["setRangeText","f",1],["setSelectionRange","f",2],["autocomplete","gs",""],["cols","gs",20],["dirName","gs",""],["disabled","gs",false],["form","g",null],["maxLength","gs",-1],["minLength","gs",-1],["name","gs",""],["placeholder","gs",""],["readOnly","gs",false],["required","gs",false],["rows","gs",2],["wrap","gs",""],["type","g","textarea"],["defaultValue","gs",""],["value","gs",""],["textLength","g",0],["willValidate","g",true],["validity","g",["O","ValidityState"]],["validationMessage","g",""],["labels","g",["O","NodeList"]],["selectionStart","gs",0],["selectionEnd","gs",0],["selectionDirection","gs","forward"]],["Symbol(Symbol.toStringTag)"]],["HTMLTimeElement","HTMLElement",[["dateTime","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLTitleElement","HTMLElement",[["text","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLTrackElement","HTMLElement",[["kind","gs","subtitles"],["src","gs",""],["srclang","gs",""],["label","gs",""],["default","gs",false],["readyState","g",0],["track","g",["O","TextTrack"]],["NONE","v",0],["LOADING","v",1],["LOADED","v",2],["ERROR","v",3]],["Symbol(Symbol.toStringTag)"]],["HTMLUListElement","HTMLElement",[["compact","gs",false],["type","gs",""]],["Symbol(Symbol.toStringTag)"]],["HTMLUnknownElement","HTMLElement",[],["Symbol(Symbol.toStringTag)"]],["HTMLVideoElement","HTMLMediaElement",[["getVideoPlaybackQuality","f",0],["requestPictureInPicture","f",0],["requestVideoFrameCallback","f",1],["cancelVideoFrameCallback","f",1],["width","gs",0],["height","gs",0],["videoWidth","g",0],["videoHeight","g",0],["poster","gs",""],["mozParsedFrames","g",0],["mozDecodedFrames","g",0],["mozPresentedFrames","g",0],["mozPaintedFrames","g",0],["mozFrameDelay","g",0],["mozHasAudio","g",false],["onenterpictureinpicture","gs",null],["onleavepictureinpicture","gs",null],["disablePictureInPicture","gs",false]],["Symbol(Symbol.toStringTag)"]],["Headers","",[["append","f",2],["delete","f",1],["get","f",1],["getSetCookie","f",0],["has","f",1],["set","f",2],["entries","f",0],["keys","f",0],["values","f",0],["forEach","f",1]],["Symbol(Symbol.toStringTag)","Symbol(Symbol.iterator)"]],["History","",[["go","f",0],["back","f",0],["forward","f",0],["pushState","f",2],["replaceState","f",2],["length","g",1],["scrollRestoration","gs","auto"],["state","g",null]],["Symbol(Symbol.toStringTag)"]],["ImageData","",[["width","g",1],["height","g",1],["data","g",["O","Uint8ClampedArray"]]],["Symbol(Symbol.toStringTag)"]],["LockManager","",[["request","f",2],["query","f",0]],["Symbol(Symbol.toStringTag)"]],["MediaDevices","EventTarget",[["getSupportedConstraints","f",0],["enumerateDevices","f",0],["getUserMedia","f",0],["getDisplayMedia","f",0],["selectAudioOutput","f",0],["ondevicechange","gs",null]],["Symbol(Symbol.toStringTag)"]],["MediaQueryList","EventTarget",[["addListener","f",1],["removeListener","f",1],["media","g","(min-width: 1px)"],["matches","g",true],["onchange","gs",null]],["Symbol(Symbol.toStringTag)"]],["MediaSession","",[["setActionHandler","f",2],["setPositionState","f",0],["metadata","gs",null],["playbackState","gs","none"]],["Symbol(Symbol.toStringTag)"]],["MimeTypeArray","",[["item","f",1],["namedItem","f",1],["length","g",2]],["Symbol(Symbol.iterator)","Symbol(Symbol.toStringTag)"]],["MutationObserver","",[["observe","f",1],["disconnect","f",0],["takeRecords","f",0]],["Symbol(Symbol.toStringTag)"]],["NamedNodeMap","",[["getNamedItem","f",1],["setNamedItem","f",1],["removeNamedItem","f",1],["item","f",1],["getNamedItemNS","f",2],["setNamedItemNS","f",1],["removeNamedItemNS","f",2],["length","g",0]],["Symbol(Symbol.iterator)","Symbol(Symbol.toStringTag)"]],["Navigator","",[["javaEnabled","f",0],["getGamepads","f",0],["requestMIDIAccess","f",0],["mozGetUserMedia","f",3],["sendBeacon","f",1],["requestMediaKeySystemAccess","f",2],["getAutoplayPolicy","f",1],["registerProtocolHandler","f",2],["taintEnabled","f",0],["permissions","g",["O","Permissions"]],["mimeTypes","g",["O","MimeTypeArray"]],["plugins","g",["O","PluginArray"]],["pdfViewerEnabled","g",true],["doNotTrack","g","unspecified"],["maxTouchPoints","g",0],["mediaCapabilities","g",["O","MediaCapabilities"]],["oscpu","g","Linux x86_64"],["vendor","g",""],["vendorSub","g",""],["productSub","g","20100101"],["cookieEnabled","g",true],["buildID","g","20181001000000"],["serial","g",["O","Serial"]],["mediaDevices","g",["O","MediaDevices"]],["serviceWorker","g",["O","ServiceWorkerContainer"]],["credentials","g",["O","CredentialsContainer"]],["clipboard","g",["O","Clipboard"]],["mediaSession","g",["O","MediaSession"]],["userActivation","g",["O","UserActivation"]],["wakeLock","g",["O","WakeLock"]],["login","g",["O","NavigatorLogin"]],["globalPrivacyControl","g",false],["webdriver","g",false],["hardwareConcurrency","g",16],["geolocation","g",["O","Geolocation"]],["appCodeName","g","Mozilla"],["appName","g","Netscape"],["appVersion","g","5.0 (X11)"],["platform","g","Linux x86_64"],["userAgent","g","Mozilla/5.0 (X11; Linux x86_64; rv:162.0) Gecko/20100101 Firefox/162.0"],["product","g","Gecko"],["language","g","en-US"],["languages","g",["O","Array"]],["locks","g",["O","LockManager"]],["onLine","g",true],["storage","g",["O","StorageManager"]]],["Symbol(Symbol.toStringTag)"]],["NodeList","",[["item","f",1],["keys","f",0],["values","f",0],["entries","f",0],["forEach","f",1],["length","g",2]],["Symbol(Symbol.iterator)","Symbol(Symbol.toStringTag)"]],["PerformanceNavigation","",[["toJSON","f",0],["type","g",0],["redirectCount","g",0],["TYPE_NAVIGATE","v",0],["TYPE_RELOAD","v",1],["TYPE_BACK_FORWARD","v",2],["TYPE_RESERVED","v",255]],["Symbol(Symbol.toStringTag)"]],["PerformanceTiming","",[["toJSON","f",0],["navigationStart","g",1797680300710],["unloadEventStart","g",0],["unloadEventEnd","g",0],["redirectStart","g",0],["redirectEnd","g",0],["fetchStart","g",1797680300710],["domainLookupStart","g",1797680300710],["domainLookupEnd","g",1797680300710],["connectStart","g",1797680300710],["connectEnd","g",1797680300710],["secureConnectionStart","g",0],["requestStart","g",1797680300723],["responseStart","g",1797680300723],["responseEnd","g",1797680300723],["domLoading","g",1797680300750],["domInteractive","g",0],["domContentLoadedEventStart","g",0],["domContentLoadedEventEnd","g",0],["domComplete","g",0],["loadEventStart","g",0],["loadEventEnd","g",0]],["Symbol(Symbol.toStringTag)"]],["Permissions","",[["query","f",1]],["Symbol(Symbol.toStringTag)"]],["PluginArray","",[["refresh","f",0],["item","f",1],["namedItem","f",1],["length","g",5]],["Symbol(Symbol.iterator)","Symbol(Symbol.toStringTag)"]],["Range","AbstractRange",[["setStart","f",2],["setEnd","f",2],["setStartBefore","f",1],["setStartAfter","f",1],["setEndBefore","f",1],["setEndAfter","f",1],["collapse","f",0],["selectNode","f",1],["selectNodeContents","f",1],["compareBoundaryPoints","f",2],["deleteContents","f",0],["extractContents","f",0],["cloneContents","f",0],["insertNode","f",1],["surroundContents","f",1],["cloneRange","f",0],["detach","f",0],["isPointInRange","f",2],["comparePoint","f",2],["intersectsNode","f",1],["createContextualFragment","f",1],["getClientRects","f",0],["getBoundingClientRect","f",0],["toString","f",0],["commonAncestorContainer","g",["D"]],["START_TO_START","v",0],["START_TO_END","v",1],["END_TO_END","v",2],["END_TO_START","v",3]],["Symbol(Symbol.toStringTag)"]],["SVGElement","Element",[["focus","f",0],["blur","f",0],["id","gs",""],["className","g",["O","SVGAnimatedString"]],["ownerSVGElement","g",null],["viewportElement","g",null],["nonce","gs",""],["style","gs",["O","CSSStyleProperties"]],["attributeStyleMap","g",["O","StylePropertyMap"]],["onabort","gs",null],["onblur","gs",null],["onfocus","gs",null],["oncancel","gs",null],["onauxclick","gs",null],["onbeforeinput","gs",null],["onbeforematch","gs",null],["onbeforetoggle","gs",null],["oncanplay","gs",null],["oncanplaythrough","gs",null],["onchange","gs",null],["onclick","gs",null],["onclose","gs",null],["oncontentvisibilityautostatechange","gs",null],["oncontextlost","gs",null],["oncontextmenu","gs",null],["oncommand","gs",null],["oncontextrestored","gs",null],["oncopy","gs",null],["oncuechange","gs",null],["oncut","gs",null],["ondblclick","gs",null],["ondrag","gs",null],["ondragend","gs",null],["ondragenter","gs",null],["ondragexit","gs",null],["ondragleave","gs",null],["ondragover","gs",null],["ondragstart","gs",null],["ondrop","gs",null],["ondurationchange","gs",null],["onemptied","gs",null],["onended","gs",null],["onformdata","gs",null],["oninput","gs",null],["oninvalid","gs",null],["onkeydown","gs",null],["onkeypress","gs",null],["onkeyup","gs",null],["onload","gs",null],["onloadeddata","gs",null],["onloadedmetadata","gs",null],["onloadstart","gs",null],["onmousedown","gs",null],["onmouseenter","gs",null],["onmouseleave","gs",null],["onmousemove","gs",null],["onmouseout","gs",null],["onmouseover","gs",null],["onmouseup","gs",null],["onwheel","gs",null],["onpaste","gs",null],["onpause","gs",null],["onplay","gs",null],["onplaying","gs",null],["onprogress","gs",null],["onratechange","gs",null],["onreset","gs",null],["onresize","gs",null],["onscroll","gs",null],["onscrollend","gs",null],["onsecuritypolicyviolation","gs",null],["onseeked","gs",null],["onseeking","gs",null],["onselect","gs",null],["onslotchange","gs",null],["onstalled","gs",null],["onsubmit","gs",null],["onsuspend","gs",null],["ontimeupdate","gs",null],["onvolumechange","gs",null],["onwaiting","gs",null],["onselectstart","gs",null],["onselectionchange","gs",null],["ontoggle","gs",null],["onpointercancel","gs",null],["onpointerdown","gs",null],["onpointerup","gs",null],["onpointermove","gs",null],["onpointerout","gs",null],["onpointerover","gs",null],["onpointerenter","gs",null],["onpointerleave","gs",null],["onpointerrawupdate","gs",null],["ongotpointercapture","gs",null],["onlostpointercapture","gs",null],["onmozfullscreenchange","gs",null],["onmozfullscreenerror","gs",null],["onanimationcancel","gs",null],["onanimationend","gs",null],["onanimationiteration","gs",null],["onanimationstart","gs",null],["ontransitioncancel","gs",null],["ontransitionend","gs",null],["ontransitionrun","gs",null],["ontransitionstart","gs",null],["onwebkitanimationend","gs",null],["onwebkitanimationiteration","gs",null],["onwebkitanimationstart","gs",null],["onwebkittransitionend","gs",null],["dataset","g",["O","DOMStringMap"]],["autofocus","gs",false],["tabIndex","gs",-1],["onerror","gs",null]],["Symbol(Symbol.toStringTag)"]],["SVGGraphicsElement","SVGElement",[["getBBox","f",0],["getCTM","f",0],["getScreenCTM","f",0],["transform","g",["O","SVGAnimatedTransformList"]],["requiredExtensions","g",["O","SVGStringList"]],["systemLanguage","g",["O","SVGStringList"]]],["Symbol(Symbol.toStringTag)"]],["SVGAElement","SVGGraphicsElement",[["target","g",["O","SVGAnimatedString"]],["download","gs",""],["ping","gs",""],["rel","gs",""],["referrerPolicy","gs",""],["relList","gs",["O","DOMTokenList"]],["origin","g",""],["protocol","gs",":"],["username","gs",""],["password","gs",""],["host","gs",""],["hostname","gs",""],["port","gs",""],["pathname","gs",""],["search","gs",""],["hash","gs",""],["hreflang","gs",""],["type","gs",""],["href","g",["O","SVGAnimatedString"]]],["Symbol(Symbol.toStringTag)"]],["SVGGeometryElement","SVGGraphicsElement",[["isPointInFill","f",0],["isPointInStroke","f",0],["getTotalLength","f",0],["getPointAtLength","f",1],["pathLength","g",["O","SVGAnimatedNumber"]]],["Symbol(Symbol.toStringTag)"]],["SVGCircleElement","SVGGeometryElement",[["cx","g",["O","SVGAnimatedLength"]],["cy","g",["O","SVGAnimatedLength"]],["r","g",["O","SVGAnimatedLength"]]],["Symbol(Symbol.toStringTag)"]],["SVGClipPathElement","SVGElement",[["clipPathUnits","g",["O","SVGAnimatedEnumeration"]],["transform","g",["O","SVGAnimatedTransformList"]]],["Symbol(Symbol.toStringTag)"]],["SVGDefsElement","SVGGraphicsElement",[],["Symbol(Symbol.toStringTag)"]],["SVGDescElement","SVGElement",[],["Symbol(Symbol.toStringTag)"]],["SVGEllipseElement","SVGGeometryElement",[["cx","g",["O","SVGAnimatedLength"]],["cy","g",["O","SVGAnimatedLength"]],["rx","g",["O","SVGAnimatedLength"]],["ry","g",["O","SVGAnimatedLength"]]],["Symbol(Symbol.toStringTag)"]],["SVGFilterElement","SVGElement",[["filterUnits","g",["O","SVGAnimatedEnumeration"]],["primitiveUnits","g",["O","SVGAnimatedEnumeration"]],["x","g",["O","SVGAnimatedLength"]],["y","g",["O","SVGAnimatedLength"]],["width","g",["O","SVGAnimatedLength"]],["height","g",["O","SVGAnimatedLength"]],["href","g",["O","SVGAnimatedString"]]],["Symbol(Symbol.toStringTag)"]],["SVGForeignObjectElement","SVGGraphicsElement",[["x","g",["O","SVGAnimatedLength"]],["y","g",["O","SVGAnimatedLength"]],["width","g",["O","SVGAnimatedLength"]],["height","g",["O","SVGAnimatedLength"]]],["Symbol(Symbol.toStringTag)"]],["SVGGElement","SVGGraphicsElement",[],["Symbol(Symbol.toStringTag)"]],["SVGGradientElement","SVGElement",[["gradientUnits","g",["O","SVGAnimatedEnumeration"]],["gradientTransform","g",["O","SVGAnimatedTransformList"]],["spreadMethod","g",["O","SVGAnimatedEnumeration"]],["href","g",["O","SVGAnimatedString"]],["SVG_SPREADMETHOD_UNKNOWN","v",0],["SVG_SPREADMETHOD_PAD","v",1],["SVG_SPREADMETHOD_REFLECT","v",2],["SVG_SPREADMETHOD_REPEAT","v",3]],["Symbol(Symbol.toStringTag)"]],["SVGImageElement","SVGGraphicsElement",[["decode","f",0],["x","g",["O","SVGAnimatedLength"]],["y","g",["O","SVGAnimatedLength"]],["width","g",["O","SVGAnimatedLength"]],["height","g",["O","SVGAnimatedLength"]],["preserveAspectRatio","g",["O","SVGAnimatedPreserveAspectRatio"]],["crossOrigin","gs",null],["fetchPriority","gs","auto"],["referrerPolicy","gs",""],["decoding","gs","auto"],["href","g",["O","SVGAnimatedString"]]],["Symbol(Symbol.toStringTag)"]],["SVGLineElement","SVGGeometryElement",[["x1","g",["O","SVGAnimatedLength"]],["y1","g",["O","SVGAnimatedLength"]],["x2","g",["O","SVGAnimatedLength"]],["y2","g",["O","SVGAnimatedLength"]]],["Symbol(Symbol.toStringTag)"]],["SVGLinearGradientElement","SVGGradientElement",[["x1","g",["O","SVGAnimatedLength"]],["y1","g",["O","SVGAnimatedLength"]],["x2","g",["O","SVGAnimatedLength"]],["y2","g",["O","SVGAnimatedLength"]]],["Symbol(Symbol.toStringTag)"]],["SVGMarkerElement","SVGElement",[["setOrientToAuto","f",0],["setOrientToAngle","f",1],["refX","g",["O","SVGAnimatedLength"]],["refY","g",["O","SVGAnimatedLength"]],["markerUnits","g",["O","SVGAnimatedEnumeration"]],["markerWidth","g",["O","SVGAnimatedLength"]],["markerHeight","g",["O","SVGAnimatedLength"]],["orientType","g",["O","SVGAnimatedEnumeration"]],["orientAngle","g",["O","SVGAnimatedAngle"]],["viewBox","g",["O","SVGAnimatedRect"]],["preserveAspectRatio","g",["O","SVGAnimatedPreserveAspectRatio"]],["SVG_MARKERUNITS_UNKNOWN","v",0],["SVG_MARKERUNITS_USERSPACEONUSE","v",1],["SVG_MARKERUNITS_STROKEWIDTH","v",2],["SVG_MARKER_ORIENT_UNKNOWN","v",0],["SVG_MARKER_ORIENT_AUTO","v",1],["SVG_MARKER_ORIENT_ANGLE","v",2],["SVG_MARKER_ORIENT_AUTO_START_REVERSE","v",3]],["Symbol(Symbol.toStringTag)"]],["SVGMaskElement","SVGElement",[["maskUnits","g",["O","SVGAnimatedEnumeration"]],["maskContentUnits","g",["O","SVGAnimatedEnumeration"]],["x","g",["O","SVGAnimatedLength"]],["y","g",["O","SVGAnimatedLength"]],["width","g",["O","SVGAnimatedLength"]],["height","g",["O","SVGAnimatedLength"]],["SVG_MASKTYPE_LUMINANCE","v",0],["SVG_MASKTYPE_ALPHA","v",1]],["Symbol(Symbol.toStringTag)"]],["SVGMetadataElement","SVGElement",[],["Symbol(Symbol.toStringTag)"]],["SVGPathElement","SVGGeometryElement",[["getPathSegmentAtLength","f",1],["getPathData","f",0],["setPathData","f",1]],["Symbol(Symbol.toStringTag)"]],["SVGPatternElement","SVGElement",[["patternUnits","g",["O","SVGAnimatedEnumeration"]],["patternContentUnits","g",["O","SVGAnimatedEnumeration"]],["patternTransform","g",["O","SVGAnimatedTransformList"]],["x","g",["O","SVGAnimatedLength"]],["y","g",["O","SVGAnimatedLength"]],["width","g",["O","SVGAnimatedLength"]],["height","g",["O","SVGAnimatedLength"]],["viewBox","g",["O","SVGAnimatedRect"]],["preserveAspectRatio","g",["O","SVGAnimatedPreserveAspectRatio"]],["href","g",["O","SVGAnimatedString"]]],["Symbol(Symbol.toStringTag)"]],["SVGPolygonElement","SVGGeometryElement",[["points","g",["O","SVGPointList"]],["animatedPoints","g",["O","SVGPointList"]]],["Symbol(Symbol.toStringTag)"]],["SVGPolylineElement","SVGGeometryElement",[["points","g",["O","SVGPointList"]],["animatedPoints","g",["O","SVGPointList"]]],["Symbol(Symbol.toStringTag)"]],["SVGRadialGradientElement","SVGGradientElement",[["cx","g",["O","SVGAnimatedLength"]],["cy","g",["O","SVGAnimatedLength"]],["r","g",["O","SVGAnimatedLength"]],["fx","g",["O","SVGAnimatedLength"]],["fy","g",["O","SVGAnimatedLength"]],["fr","g",["O","SVGAnimatedLength"]]],["Symbol(Symbol.toStringTag)"]],["SVGRectElement","SVGGeometryElement",[["x","g",["O","SVGAnimatedLength"]],["y","g",["O","SVGAnimatedLength"]],["width","g",["O","SVGAnimatedLength"]],["height","g",["O","SVGAnimatedLength"]],["rx","g",["O","SVGAnimatedLength"]],["ry","g",["O","SVGAnimatedLength"]]],["Symbol(Symbol.toStringTag)"]],["SVGSVGElement","SVGGraphicsElement",[["suspendRedraw","f",1],["unsuspendRedraw","f",1],["unsuspendRedrawAll","f",0],["forceRedraw","f",0],["pauseAnimations","f",0],["unpauseAnimations","f",0],["animationsPaused","f",0],["getCurrentTime","f",0],["setCurrentTime","f",1],["deselectAll","f",0],["createSVGNumber","f",0],["createSVGLength","f",0],["createSVGAngle","f",0],["createSVGPoint","f",0],["createSVGMatrix","f",0],["createSVGRect","f",0],["createSVGTransform","f",0],["createSVGTransformFromMatrix","f",0],["getElementById","f",1],["x","g",["O","SVGAnimatedLength"]],["y","g",["O","SVGAnimatedLength"]],["width","g",["O","SVGAnimatedLength"]],["height","g",["O","SVGAnimatedLength"]],["currentScale","gs",1],["currentTranslate","g",["O","SVGPoint"]],["viewBox","g",["O","SVGAnimatedRect"]],["preserveAspectRatio","g",["O","SVGAnimatedPreserveAspectRatio"]],["zoomAndPan","gs",2],["SVG_ZOOMANDPAN_UNKNOWN","v",0],["SVG_ZOOMANDPAN_DISABLE","v",1],["SVG_ZOOMANDPAN_MAGNIFY","v",2]],["Symbol(Symbol.toStringTag)"]],["SVGScriptElement","SVGElement",[["type","gs",""],["async","gs",true],["defer","gs",false],["crossOrigin","gs",null],["fetchPriority","gs","auto"],["referrerPolicy","gs",""],["href","g",["O","SVGAnimatedString"]]],["Symbol(Symbol.toStringTag)"]],["SVGStopElement","SVGElement",[["offset","g",["O","SVGAnimatedNumber"]]],["Symbol(Symbol.toStringTag)"]],["SVGStyleElement","SVGElement",[["disabled","gs",false],["type","gs",""],["media","gs",""],["title","gs",""],["sheet","g",null]],["Symbol(Symbol.toStringTag)"]],["SVGSwitchElement","SVGGraphicsElement",[],["Symbol(Symbol.toStringTag)"]],["SVGSymbolElement","SVGGraphicsElement",[["viewBox","g",["O","SVGAnimatedRect"]],["preserveAspectRatio","g",["O","SVGAnimatedPreserveAspectRatio"]],["requiredExtensions","g",["O","SVGStringList"]],["systemLanguage","g",["O","SVGStringList"]]],["Symbol(Symbol.toStringTag)"]],["SVGTextContentElement","SVGGraphicsElement",[["getNumberOfChars","f",0],["getComputedTextLength","f",0],["getSubStringLength","f",2],["getStartPositionOfChar","f",1],["getEndPositionOfChar","f",1],["getExtentOfChar","f",1],["getRotationOfChar","f",1],["getCharNumAtPosition","f",0],["selectSubString","f",2],["textLength","g",["O","SVGAnimatedLength"]],["lengthAdjust","g",["O","SVGAnimatedEnumeration"]],["LENGTHADJUST_UNKNOWN","v",0],["LENGTHADJUST_SPACING","v",1],["LENGTHADJUST_SPACINGANDGLYPHS","v",2]],["Symbol(Symbol.toStringTag)"]],["SVGTextPositioningElement","SVGTextContentElement",[["x","g",["O","SVGAnimatedLengthList"]],["y","g",["O","SVGAnimatedLengthList"]],["dx","g",["O","SVGAnimatedLengthList"]],["dy","g",["O","SVGAnimatedLengthList"]],["rotate","g",["O","SVGAnimatedNumberList"]]],["Symbol(Symbol.toStringTag)"]],["SVGTSpanElement","SVGTextPositioningElement",[],["Symbol(Symbol.toStringTag)"]],["SVGTextElement","SVGTextPositioningElement",[],["Symbol(Symbol.toStringTag)"]],["SVGTextPathElement","SVGTextContentElement",[["startOffset","g",["O","SVGAnimatedLength"]],["method","g",["O","SVGAnimatedEnumeration"]],["spacing","g",["O","SVGAnimatedEnumeration"]],["side","g",["O","SVGAnimatedEnumeration"]],["href","g",["O","SVGAnimatedString"]],["TEXTPATH_METHODTYPE_UNKNOWN","v",0],["TEXTPATH_METHODTYPE_ALIGN","v",1],["TEXTPATH_METHODTYPE_STRETCH","v",2],["TEXTPATH_SPACINGTYPE_UNKNOWN","v",0],["TEXTPATH_SPACINGTYPE_AUTO","v",1],["TEXTPATH_SPACINGTYPE_EXACT","v",2],["TEXTPATH_SIDETYPE_UNKNOWN","v",0],["TEXTPATH_SIDETYPE_LEFT","v",1],["TEXTPATH_SIDETYPE_RIGHT","v",2]],["Symbol(Symbol.toStringTag)"]],["SVGTitleElement","SVGElement",[],["Symbol(Symbol.toStringTag)"]],["SVGUseElement","SVGGraphicsElement",[["x","g",["O","SVGAnimatedLength"]],["y","g",["O","SVGAnimatedLength"]],["width","g",["O","SVGAnimatedLength"]],["height","g",["O","SVGAnimatedLength"]],["href","g",["O","SVGAnimatedString"]]],["Symbol(Symbol.toStringTag)"]],["SVGViewElement","SVGElement",[["viewBox","g",["O","SVGAnimatedRect"]],["preserveAspectRatio","g",["O","SVGAnimatedPreserveAspectRatio"]],["zoomAndPan","gs",2],["SVG_ZOOMANDPAN_UNKNOWN","v",0],["SVG_ZOOMANDPAN_DISABLE","v",1],["SVG_ZOOMANDPAN_MAGNIFY","v",2]],["Symbol(Symbol.toStringTag)"]],["Screen","EventTarget",[["mozLockOrientation","f",1],["mozUnlockOrientation","f",0],["availWidth","g",1366],["availHeight","g",768],["width","g",1366],["height","g",768],["colorDepth","g",24],["pixelDepth","g",24],["top","g",0],["left","g",0],["availTop","g",0],["availLeft","g",0],["mozOrientation","g","landscape-primary"],["onmozorientationchange","gs",null],["orientation","g",["O","ScreenOrientation"]]],["Symbol(Symbol.toStringTag)"]],["ScreenOrientation","EventTarget",[["lock","f",1],["unlock","f",0],["type","g","landscape-primary"],["angle","g",0],["onchange","gs",null]],["Symbol(Symbol.toStringTag)"]],["Selection","",[["getRangeAt","f",1],["addRange","f",1],["removeRange","f",1],["removeAllRanges","f",0],["empty","f",0],["getComposedRanges","f",0],["collapse","f",1],["setPosition","f",1],["collapseToStart","f",0],["collapseToEnd","f",0],["extend","f",1],["setBaseAndExtent","f",4],["selectAllChildren","f",1],["modify","f",0],["deleteFromDocument","f",0],["containsNode","f",1],["toString","f",0],["anchorNode","g",null],["anchorOffset","g",0],["focusNode","g",null],["focusOffset","g",0],["isCollapsed","g",true],["rangeCount","g",0],["type","g","None"],["direction","g","none"],["caretBidiLevel","gs",null]],["Symbol(Symbol.toStringTag)"]],["ServiceWorkerContainer","EventTarget",[["register","f",1],["getRegistration","f",0],["getRegistrations","f",0],["startMessages","f",0],["controller","g",null],["ready","g",["O","Promise"]],["oncontrollerchange","gs",null],["onmessage","gs",null],["onmessageerror","gs",null]],["Symbol(Symbol.toStringTag)"]],["Storage","",[["key","f",1],["getItem","f",1],["setItem","f",2],["removeItem","f",1],["clear","f",0],["length","g",0]],["Symbol(Symbol.toStringTag)"]],["StorageManager","",[["persisted","f",0],["persist","f",0],["estimate","f",0],["getDirectory","f",0]],["Symbol(Symbol.toStringTag)"]],["StyleSheetList","",[["item","f",1],["length","g",0]],["Symbol(Symbol.iterator)","Symbol(Symbol.toStringTag)"]],["SubtleCrypto","",[["encrypt","f",3],["decrypt","f",3],["sign","f",3],["verify","f",4],["digest","f",2],["generateKey","f",3],["deriveKey","f",5],["deriveBits","f",2],["importKey","f",5],["exportKey","f",2],["wrapKey","f",4],["unwrapKey","f",7]],["Symbol(Symbol.toStringTag)"]],["Text","CharacterData",[["splitText","f",1],["wholeText","g","x"],["assignedSlot","g",null]],["Symbol(Symbol.toStringTag)"]],["TextDecoder","",[["decode","f",0],["encoding","g","utf-8"],["fatal","g",false],["ignoreBOM","g",false]],["Symbol(Symbol.toStringTag)"]],["TextEncoder","",[["encode","f",0],["encodeInto","f",2],["encoding","g","utf-8"]],["Symbol(Symbol.toStringTag)"]],["TextMetrics","",[["width","g",5.2833333015441895],["actualBoundingBoxLeft","g",0],["actualBoundingBoxRight","g",6],["fontBoundingBoxAscent","g",11],["fontBoundingBoxDescent","g",3],["actualBoundingBoxAscent","g",6],["actualBoundingBoxDescent","g",0],["emHeightAscent","g",7.857142857142857],["emHeightDescent","g",2.1428571428571432],["hangingBaseline","g",6],["alphabeticBaseline","g",0],["ideographicBaseline","g",-3]],["Symbol(Symbol.toStringTag)"]],["TextTrackList","EventTarget",[["getTrackById","f",1],["length","g",0],["onchange","gs",null],["onaddtrack","gs",null],["onremovetrack","gs",null]],["Symbol(Symbol.iterator)","Symbol(Symbol.toStringTag)"]],["TimeRanges","",[["start","f",1],["end","f",1],["length","g",0]],["Symbol(Symbol.toStringTag)"]],["TreeWalker","",[["parentNode","f",0],["firstChild","f",0],["lastChild","f",0],["previousSibling","f",0],["nextSibling","f",0],["previousNode","f",0],["nextNode","f",0],["root","g",["D"]],["whatToShow","g",4294967295],["filter","g",null],["currentNode","gs",["D"]]],["Symbol(Symbol.toStringTag)"]],["URL","",[["toJSON","f",0],["toString","f",0],["href","gs","http://x/"],["origin","g","http://x"],["protocol","gs","http:"],["username","gs",""],["password","gs",""],["host","gs","x"],["hostname","gs","x"],["port","gs",""],["pathname","gs","/"],["search","gs",""],["searchParams","g",["O","URLSearchParams"]],["hash","gs",""]],["Symbol(Symbol.toStringTag)"]],["URLSearchParams","",[["append","f",2],["delete","f",1],["get","f",1],["getAll","f",1],["has","f",1],["set","f",2],["sort","f",0],["entries","f",0],["keys","f",0],["values","f",0],["forEach","f",1],["toString","f",0],["size","g",0]],["Symbol(Symbol.toStringTag)","Symbol(Symbol.iterator)"]],["UserActivation","",[["hasBeenActive","g",false],["isActive","g",false]],["Symbol(Symbol.toStringTag)"]],["ValidityState","",[["valueMissing","g",false],["typeMismatch","g",false],["patternMismatch","g",false],["tooLong","g",false],["tooShort","g",false],["rangeUnderflow","g",false],["rangeOverflow","g",false],["stepMismatch","g",false],["badInput","g",false],["customError","g",false],["valid","g",true]],["Symbol(Symbol.toStringTag)"]],["VisualViewport","EventTarget",[["offsetLeft","g",0],["offsetTop","g",0],["pageLeft","g",0],["pageTop","g",0],["width","g",1366],["height","g",768],["scale","g",1],["onresize","gs",null],["onscroll","gs",null],["onscrollend","gs",null]],["Symbol(Symbol.toStringTag)"]],["WakeLock","",[["request","f",0]],["Symbol(Symbol.toStringTag)"]],["XMLHttpRequestEventTarget","EventTarget",[["onloadstart","gs",null],["onprogress","gs",null],["onabort","gs",null],["onerror","gs",null],["onload","gs",null],["ontimeout","gs",null],["onloadend","gs",null]],["Symbol(Symbol.toStringTag)"]],["XMLHttpRequest","XMLHttpRequestEventTarget",[["open","f",2],["setRequestHeader","f",2],["send","f",0],["abort","f",0],["getResponseHeader","f",1],["getAllResponseHeaders","f",0],["overrideMimeType","f",1],["onreadystatechange","gs",null],["readyState","g",0],["timeout","gs",0],["withCredentials","gs",false],["upload","g",["O","XMLHttpRequestUpload"]],["responseURL","g",""],["status","g",0],["statusText","g",""],["responseType","gs",""],["response","g",""],["responseText","g",""],["responseXML","g",null],["mozAnon","g",false],["mozSystem","g",false],["UNSENT","v",0],["OPENED","v",1],["HEADERS_RECEIVED","v",2],["LOADING","v",3],["DONE","v",4]],["Symbol(Symbol.toStringTag)"]]];
  const HTML_TAG_IFACES = {"a":"HTMLAnchorElement","applet":"HTMLUnknownElement","area":"HTMLAreaElement","audio":"HTMLAudioElement","base":"HTMLBaseElement","bgsound":"HTMLUnknownElement","blink":"HTMLUnknownElement","blockquote":"HTMLQuoteElement","body":"HTMLBodyElement","br":"HTMLBRElement","button":"HTMLButtonElement","canvas":"HTMLCanvasElement","caption":"HTMLTableCaptionElement","col":"HTMLTableColElement","colgroup":"HTMLTableColElement","data":"HTMLDataElement","datalist":"HTMLDataListElement","del":"HTMLModElement","details":"HTMLDetailsElement","dialog":"HTMLDialogElement","dir":"HTMLDirectoryElement","div":"HTMLDivElement","dl":"HTMLDListElement","embed":"HTMLEmbedElement","fieldset":"HTMLFieldSetElement","font":"HTMLFontElement","form":"HTMLFormElement","frame":"HTMLFrameElement","frameset":"HTMLFrameSetElement","h1":"HTMLHeadingElement","h2":"HTMLHeadingElement","h3":"HTMLHeadingElement","h4":"HTMLHeadingElement","h5":"HTMLHeadingElement","h6":"HTMLHeadingElement","head":"HTMLHeadElement","hr":"HTMLHRElement","html":"HTMLHtmlElement","iframe":"HTMLIFrameElement","img":"HTMLImageElement","input":"HTMLInputElement","ins":"HTMLModElement","isindex":"HTMLUnknownElement","keygen":"HTMLUnknownElement","label":"HTMLLabelElement","legend":"HTMLLegendElement","li":"HTMLLIElement","link":"HTMLLinkElement","listing":"HTMLPreElement","map":"HTMLMapElement","marquee":"HTMLMarqueeElement","menu":"HTMLMenuElement","menuitem":"HTMLUnknownElement","meta":"HTMLMetaElement","meter":"HTMLMeterElement","multicol":"HTMLUnknownElement","nextid":"HTMLUnknownElement","object":"HTMLObjectElement","ol":"HTMLOListElement","optgroup":"HTMLOptGroupElement","option":"HTMLOptionElement","output":"HTMLOutputElement","p":"HTMLParagraphElement","param":"HTMLParamElement","picture":"HTMLPictureElement","pre":"HTMLPreElement","progress":"HTMLProgressElement","q":"HTMLQuoteElement","script":"HTMLScriptElement","select":"HTMLSelectElement","slot":"HTMLSlotElement","source":"HTMLSourceElement","spacer":"HTMLUnknownElement","span":"HTMLSpanElement","style":"HTMLStyleElement","table":"HTMLTableElement","tbody":"HTMLTableSectionElement","td":"HTMLTableCellElement","template":"HTMLTemplateElement","textarea":"HTMLTextAreaElement","tfoot":"HTMLTableSectionElement","th":"HTMLTableCellElement","thead":"HTMLTableSectionElement","time":"HTMLTimeElement","title":"HTMLTitleElement","tr":"HTMLTableRowElement","track":"HTMLTrackElement","ul":"HTMLUListElement","video":"HTMLVideoElement","xmp":"HTMLPreElement"};
  const SVG_TAG_IFACES = {"a":"SVGAElement","animate":"SVGAnimateElement","animateMotion":"SVGAnimateMotionElement","animateTransform":"SVGAnimateTransformElement","circle":"SVGCircleElement","clipPath":"SVGClipPathElement","defs":"SVGDefsElement","desc":"SVGDescElement","ellipse":"SVGEllipseElement","feBlend":"SVGFEBlendElement","feColorMatrix":"SVGFEColorMatrixElement","feComponentTransfer":"SVGFEComponentTransferElement","feComposite":"SVGFECompositeElement","feConvolveMatrix":"SVGFEConvolveMatrixElement","feDiffuseLighting":"SVGFEDiffuseLightingElement","feDisplacementMap":"SVGFEDisplacementMapElement","feDistantLight":"SVGFEDistantLightElement","feDropShadow":"SVGFEDropShadowElement","feFlood":"SVGFEFloodElement","feFuncA":"SVGFEFuncAElement","feFuncB":"SVGFEFuncBElement","feFuncG":"SVGFEFuncGElement","feFuncR":"SVGFEFuncRElement","feGaussianBlur":"SVGFEGaussianBlurElement","feImage":"SVGFEImageElement","feMerge":"SVGFEMergeElement","feMergeNode":"SVGFEMergeNodeElement","feMorphology":"SVGFEMorphologyElement","feOffset":"SVGFEOffsetElement","fePointLight":"SVGFEPointLightElement","feSpecularLighting":"SVGFESpecularLightingElement","feSpotLight":"SVGFESpotLightElement","feTile":"SVGFETileElement","feTurbulence":"SVGFETurbulenceElement","filter":"SVGFilterElement","foreignObject":"SVGForeignObjectElement","g":"SVGGElement","image":"SVGImageElement","line":"SVGLineElement","linearGradient":"SVGLinearGradientElement","marker":"SVGMarkerElement","mask":"SVGMaskElement","metadata":"SVGMetadataElement","mpath":"SVGMPathElement","path":"SVGPathElement","pattern":"SVGPatternElement","polygon":"SVGPolygonElement","polyline":"SVGPolylineElement","radialGradient":"SVGRadialGradientElement","rect":"SVGRectElement","script":"SVGScriptElement","set":"SVGSetElement","stop":"SVGStopElement","style":"SVGStyleElement","svg":"SVGSVGElement","switch":"SVGSwitchElement","symbol":"SVGSymbolElement","text":"SVGTextElement","textPath":"SVGTextPathElement","title":"SVGTitleElement","tspan":"SVGTSpanElement","use":"SVGUseElement","view":"SVGViewElement"};
  // Members copied from a sibling interface's implementation.
  const IFACE_BORROW = {
    HTMLAreaElement: "HTMLAnchorElement",
    HTMLButtonElement: "HTMLInputElement", HTMLSelectElement: "HTMLInputElement", HTMLTextAreaElement: "HTMLInputElement",
    HTMLFieldSetElement: "HTMLInputElement", HTMLOutputElement: "HTMLInputElement", HTMLObjectElement: "HTMLInputElement",
  };
  const BORROWABLE = new Set(["href", "protocol", "host", "hostname", "port", "pathname", "search", "hash", "origin", "username", "password",
    "toString", "validity", "checkValidity", "reportValidity", "setCustomValidity", "willValidate", "validationMessage", "labels", "form",
    "value", "name", "disabled", "type", "autocomplete", "required", "placeholder", "readOnly", "maxLength", "minLength", "selectionStart",
    "selectionEnd", "selectionDirection", "select", "setSelectionRange", "setRangeText", "defaultValue"]);
  // Results of members we don't implement, keyed "Interface.member" or "member". Firefox's
  // promise-returning methods return promises here too.
  const notAllowed = () => Promise.reject(new DOMException("The request is not allowed by the user agent or the platform in the current context.", "NotAllowedError"));
  const notSupported = () => Promise.reject(new DOMException("Operation is not supported", "NotSupportedError"));
  const METHOD_RESULTS = {
    getAnimations: () => [...ANIMATIONS.values()], checkVisibility: () => true, getClientRects: () => [], hasPointerCapture: () => false,
    canPlayType: () => "", isDefaultNamespace: () => false,
    lookupNamespaceURI: () => null, lookupPrefix: () => null,
    getBoxQuads: () => [], toJSON() { const o = {}; for (const k in this) if (typeof this[k] !== "function") o[k] = this[k]; return o; },
    "Document.hasStorageAccess": () => Promise.resolve(true), "Document.requestStorageAccess": () => Promise.resolve(),
    "Document.exitPictureInPicture": () => Promise.reject(new DOMException("No picture-in-picture element", "InvalidStateError")),
    "Document.queryCommandEnabled": () => false, "Document.queryCommandIndeterm": () => false, "Document.queryCommandState": () => false,
    "Document.queryCommandValue": () => "", "Document.createAttribute"(n) { return new Attr(null, String(n).toLowerCase(), ""); },
    "Document.createAttributeNS"(ns, n) { return new Attr(null, String(n), ""); },
    "Document.getElementsByTagNameNS"(ns, n) { return this.getElementsByTagName(n); },
    "Element.getElementsByTagNameNS"(ns, n) { return this.getElementsByTagName(n); },
    "Element.hasAttributeNS"(ns, n) { return this.hasAttribute(n); },
    "Element.getAttributeNodeNS"(ns, n) { return this.getAttributeNode ? this.getAttributeNode(n) : null; },
    "Element.mozMatchesSelector"(s) { return this.matches(s); },
    "Element.getHTML"() { return this.innerHTML; }, "Element.setHTMLUnsafe"(h) { this.innerHTML = h; }, "Element.setHTML"(h) { this.innerHTML = h; },
    "Element.setAttributeNode"(a) { const old = this.getAttributeNode ? this.getAttributeNode(a.name) : null; this.setAttribute(a.name, a.value); return old; },
    "Element.removeAttributeNode"(a) { this.removeAttribute(a.name); return a; },
    "Element.requestPointerLock": () => Promise.resolve(),
    "CharacterData.substringData"(o, c) { return this.data.substr(o, c); },
    "CharacterData.insertData"(o, d) { this.data = this.data.slice(0, o) + d + this.data.slice(o); },
    "CharacterData.deleteData"(o, c) { this.data = this.data.slice(0, o) + this.data.slice(o + c); },
    "CharacterData.replaceData"(o, c, d) { this.data = this.data.slice(0, o) + d + this.data.slice(o + c); },
    "DocumentFragment.querySelector"(s) { for (const c of this.children || []) { if (c.matches(s)) return c; const r = c.querySelector(s); if (r) return r; } return null; },
    "DocumentFragment.querySelectorAll"(s) { const out = []; for (const c of this.children || []) { if (c.matches(s)) out.push(c); out.push(...c.querySelectorAll(s)); } return out; },
    "DocumentFragment.getElementById"(id) { return METHOD_RESULTS["DocumentFragment.querySelector"].call(this, "#" + CSS.escape(String(id))); },
    "DocumentFragment.append"(...n) { for (const x of n) this.appendChild(typeof x === "string" ? DOC.createTextNode(x) : x); },
    "DocumentFragment.prepend"(...n) { const f = this.firstChild; for (const x of n) this.insertBefore(typeof x === "string" ? DOC.createTextNode(x) : x, f); },
    "DocumentFragment.replaceChildren"(...n) { while (this.firstChild) this.removeChild(this.firstChild); METHOD_RESULTS["DocumentFragment.append"].apply(this, n); },
    "HTMLSelectElement.item"(i) { return this.options ? this.options[i] || null : null; },
    "HTMLSelectElement.add"(o, b) { this.insertBefore(o, typeof b === "number" ? (this.options[b] || null) : b || null); },
    "HTMLDialogElement.requestClose"() { this.close(); },
    "Clipboard.readText": readClipboard, "Clipboard.writeText": async t => { if (!H.clipWrite(String(t))) throw refused("Writing to the clipboard needs a click or key press"); },
    "Clipboard.read": async () => { const t = await readClipboard(); return [new G.ClipboardItem({ "text/plain": new Blob([t], { type: "text/plain" }) })]; },
    "Clipboard.write": async items => {
      for (const i of items) if (i.types.includes("text/plain")) { const b = await i.getType("text/plain"); if (!H.clipWrite(await b.text())) throw refused("Writing to the clipboard needs a click or key press"); return; }
      throw refused("Only text can be written to the clipboard");
    },
    "Geolocation.getCurrentPosition"(ok, fail, o) { locate(ok, fail); }, "Geolocation.watchPosition"(ok, fail, o) { locate(ok, fail); return ++WATCHES; }, "Geolocation.clearWatch"() {},
    "CredentialsContainer.create": notSupported, "CredentialsContainer.get": notSupported, "CredentialsContainer.store": notSupported,
    "CredentialsContainer.preventSilentAccess": () => Promise.resolve(),
    "LockManager.request"(name, o, cb) { const f = typeof o === "function" ? o : cb; return Promise.resolve().then(() => f && f({ name: String(name), mode: "exclusive" })); },
    "LockManager.query": () => Promise.resolve({ held: [], pending: [] }),
    "MediaDevices.enumerateDevices": () => { H.used("devices"); return Promise.resolve([]); }, "MediaDevices.getUserMedia": getUserMedia, "MediaDevices.getDisplayMedia": notAllowed,
    "MediaDevices.selectAudioOutput": notAllowed, "MediaDevices.getSupportedConstraints": () => ({}),
    "Navigator.requestMediaKeySystemAccess": notSupported, "Navigator.requestMIDIAccess": notAllowed, "Navigator.getGamepads": () => { H.used("devices"); return []; },
    "Navigator.javaEnabled": () => false, "Navigator.taintEnabled": () => false, "Navigator.sendBeacon": () => true, "Navigator.getAutoplayPolicy": () => "allowed",
    "Permissions.query": async d => {
      const name = String(Object(d).name);
      if (!PERMISSION_NAMES.includes(name)) throw new TypeError("'" + name + "' (value of 'name' member of PermissionDescriptor) is not a valid value for enumeration PermissionName.");
      const s = new EventTarget();
      if (typeof G.PermissionStatus === "function") Object.setPrototypeOf(s, G.PermissionStatus.prototype);
      Object.defineProperties(s, { name: { value: name, enumerable: true }, state: { get: () => permissionState(name), enumerable: true }, onchange: { value: null, writable: true, enumerable: true } });
      return s;
    },
    "ServiceWorkerContainer.getRegistration": () => Promise.resolve(undefined), "ServiceWorkerContainer.getRegistrations": () => Promise.resolve([]),
    "ServiceWorkerContainer.register": () => Promise.reject(new DOMException("The operation is insecure.", "SecurityError")),
    "StorageManager.estimate": () => Promise.resolve({ usage: 0, quota: 10737418240 }), "StorageManager.persist": () => Promise.resolve(false),
    "StorageManager.persisted": () => Promise.resolve(false), "StorageManager.getDirectory": () => Promise.reject(new DOMException("Security error when calling GetDirectory", "SecurityError")),
    "SubtleCrypto.decrypt": notSupported, "SubtleCrypto.deriveBits": notSupported, "SubtleCrypto.deriveKey": notSupported, "SubtleCrypto.digest": notSupported,
    "SubtleCrypto.encrypt": notSupported, "SubtleCrypto.exportKey": notSupported, "SubtleCrypto.generateKey": notSupported, "SubtleCrypto.importKey": notSupported,
    "SubtleCrypto.sign": notSupported, "SubtleCrypto.unwrapKey": notSupported, "SubtleCrypto.verify": notSupported, "SubtleCrypto.wrapKey": notSupported,
    "WakeLock.request": notAllowed, "ScreenOrientation.lock": notSupported, "FontFaceSet.load": () => Promise.resolve([]), "FontFaceSet.check": () => true,
    "FontFaceSet.has": () => false, "FontFaceSet.forEach"() {}, "FontFaceSet.entries": () => [][Symbol.iterator](), "FontFaceSet.values": () => [][Symbol.iterator](), "FontFaceSet.keys": () => [][Symbol.iterator](),
    "Headers.getSetCookie": () => [],
  };
  const shapeAttr = { get: Element.prototype.getAttribute, has: Element.prototype.hasAttribute, set: Element.prototype.setAttribute, del: Element.prototype.removeAttribute };
  let SHAPED = false;
  const SHAPE_STUBS = [];
  H.shapeStubs = () => SHAPE_STUBS.join(" ");
  function shapeInterfaces(only) {
    const named = (f, n, len) => { Object.defineProperty(f, "name", { value: n, configurable: true }); Object.defineProperty(f, "length", { value: len, configurable: true }); return f; };
    const protoOf = n => { const C = G[n]; return typeof C === "function" && C.prototype ? C.prototype : null; };
    const BASES = [Object.prototype, Array.prototype, Function.prototype];
    const isElementIface = P => Element.prototype.isPrototypeOf(P) || P === Element.prototype;
    const resolve = (inst, def, k) => {
      if (Array.isArray(def)) {
        switch (def[0]) {
          case "U": return undefined; case "W": return G; case "D": return DOC;
          case "NaN": return NaN; case "Inf": return Infinity; case "-Inf": return -Infinity; case "S": return def[1];
          case "O": {
            const C = G[def[1]];
            if (typeof C !== "function" || !C.prototype) return null;
            const store = inst.__rc_shape || (inst.__rc_shape = {});
            if (!("o:" + k in store)) store["o:" + k] = Object.create(C.prototype);
            return store["o:" + k];
          }
          default: return null;
        }
      }
      return def;
    };
    const rows = only ? IFACE_TABLE.filter(r => only.includes(r[0])) : IFACE_TABLE;
    const ffMembers = new Map();
    for (const [name, , members] of IFACE_TABLE) ffMembers.set(name, new Set(members.map(m => m[0])));
    if (!only) {
    // 1. Real classes for interfaces that are missing or share another's class.
    for (const [name, parent] of IFACE_TABLE) {
      const C = G[name];
      // Another interface's class under this name (HTMLDocument: Document, ...).
      const aliased = typeof C === "function" && C.name !== name;
      if (typeof C === "function" && !aliased) continue;
      if (aliased && Array.prototype.isPrototypeOf(C.prototype)) continue;
      const Parent = parent ? G[parent] : null;
      if (parent && typeof Parent !== "function") continue;
      const illegal = /^(HTML|SVG).*Element$|^(DOMStringMap|ValidityState|AbstractRange|XMLHttpRequestEventTarget|StyleSheetList|FontFaceSet|WakeLock|HTMLDocument)$/.test(name);
      // Illegal to construct directly; subclasses' super() calls still work.
      let N;
      if (Parent) N = { [name]: class extends Parent { constructor(...a) { if (illegal && new.target === N) throw new TypeError("Illegal constructor."); super(...a); } } }[name];
      else N = { [name]: class { constructor() { if (illegal && new.target === N) throw new TypeError("Illegal constructor."); } } }[name];
      Object.defineProperty(G, name, { value: N, writable: true, configurable: true, enumerable: false });
    }
    // 2. Firefox's inheritance, keeping the members Firefox has that we only got from the old chain.
    for (const [name, parent, members] of IFACE_TABLE) {
      const P = protoOf(name); if (!P || BASES.includes(P)) continue;
      const want = parent ? protoOf(parent) : Object.prototype;
      if (!want) continue;
      const cur = Object.getPrototypeOf(P);
      if (cur === want || BASES.includes(cur) && cur !== Object.prototype) continue;
      if (Array.prototype.isPrototypeOf(P)) continue;
      // Members that the new chain lacks but the old chain had.
      for (let q = cur; q && q !== Object.prototype && !(q === want || q.isPrototypeOf(want)); q = Object.getPrototypeOf(q)) {
        for (const k of Object.getOwnPropertyNames(q)) {
          if (k === "constructor" || Object.prototype.hasOwnProperty.call(P, k)) continue;
          if (want && k in want) continue;
          Object.defineProperty(P, k, Object.getOwnPropertyDescriptor(q, k));
        }
      }
      try { Object.setPrototypeOf(P, want); Object.setPrototypeOf(G[name], parent ? G[parent] : Function.prototype); } catch (e) {}
    }
    // Firefox keeps document.location on the document itself.
    const locD = Object.getOwnPropertyDescriptor(Document.prototype, "location");
    if (locD && !Object.prototype.hasOwnProperty.call(DOC, "location")) {
      Object.defineProperty(DOC, "location", { get: locD.get, set: locD.set || function (v) { G.location.href = v; }, enumerable: true, configurable: false });
    }
    }
    // 3. Members.
    for (const [name, , members] of rows) {
      const P = protoOf(name); if (!P || BASES.includes(P)) continue;
      const borrowFrom = IFACE_BORROW[name] ? protoOf(IFACE_BORROW[name]) : null;
      const elem = isElementIface(P);
      for (const [k, kind, def, en] of members) {
        if (Object.prototype.hasOwnProperty.call(P, k)) continue;
        let d = null;
        // Implemented on an ancestor in our chain: Firefox has it here (too), so copy it down.
        for (let q = Object.getPrototypeOf(P); q && q !== Object.prototype && !d; q = Object.getPrototypeOf(q)) {
          if (Object.prototype.hasOwnProperty.call(q, k)) {
            const qd = Object.getOwnPropertyDescriptor(q, k);
            if (kind === "f" ? typeof qd.value === "function" : (qd.get || qd.set)) d = qd;
          }
        }
        if (!d && borrowFrom && BORROWABLE.has(k) && Object.prototype.hasOwnProperty.call(borrowFrom, k)) d = Object.getOwnPropertyDescriptor(borrowFrom, k);
        if (d) {
          if (name === "HTMLAreaElement" && !Object.prototype.hasOwnProperty.call(P, "__rc_u")) Object.defineProperty(P, "__rc_u", Object.getOwnPropertyDescriptor(borrowFrom, "__rc_u"));
          Object.defineProperty(P, k, d);
          continue;
        }
        const fail = (what) => new TypeError("'" + what + "' called on an object that does not implement interface " + name + ".");
        if (kind === "v") { Object.defineProperty(P, k, { value: resolve({}, def, k), enumerable: true }); continue; }
        if (kind === "f") {
          const r = METHOD_RESULTS[name + "." + k] || METHOD_RESULTS[k];
          const f = named({ [k](...a) { if (!P.isPrototypeOf(this)) throw fail(k); return r ? r.apply(this, a) : undefined; } }[k], k, def);
          Object.defineProperty(P, k, { value: f, writable: true, enumerable: en !== 0, configurable: true });
          SHAPE_STUBS.push(name + "." + k);
          continue;
        }
        const attr = k.toLowerCase();
        const prim = def === null || ["string", "number", "boolean"].includes(typeof def);
        const reflect = elem && prim && def !== null;
        const get = named(Object.getOwnPropertyDescriptor({ get [k]() {
          if (!P.isPrototypeOf(this)) throw fail("get " + k);
          if (reflect && shapeAttr.has.call(this, attr)) {
            if (typeof def === "boolean") return true;
            const v = shapeAttr.get.call(this, attr);
            if (typeof def === "number") { const n = parseInt(v, 10); return Number.isNaN(n) ? def : n; }
            return v;
          }
          const store = this.__rc_shape;
          if (store && ("v:" + k) in store) return store["v:" + k];
          return resolve(this, def, k);
        } }, k).get, "get " + k, 0);
        let set;
        if (kind === "g" && !elem) {
          // Our own classes may keep this member as an instance field.
          set = named(function (v) { Object.defineProperty(this, k, { value: v, writable: true, enumerable: true, configurable: true }); }, "set " + k, 1);
        } else if (kind === "gs") {
          set = named(function (v) {
            if (!P.isPrototypeOf(this)) throw fail("set " + k);
            if (reflect) {
              if (typeof def === "boolean") { if (v) shapeAttr.set.call(this, attr, ""); else shapeAttr.del.call(this, attr); }
              else shapeAttr.set.call(this, attr, String(v));
              return;
            }
            const store = this.__rc_shape || (this.__rc_shape = {});
            store["v:" + k] = v;
          }, "set " + k, 1);
        }
        Object.defineProperty(P, k, { get, set, enumerable: en !== 0, configurable: true });
      }
    }
    // 4. Firefox's order; drop members Firefox doesn't have anywhere on the chain.
    for (const [name, parent, members] of rows) {
      const P = protoOf(name); if (!P || BASES.includes(P)) continue;
      const order = members.map(m => m[0]);
      const ffChain = new Set();
      for (let n = parent; n; n = (IFACE_TABLE.find(r => r[0] === n) || [])[1]) for (const k of ffMembers.get(n) || []) ffChain.add(k);
      const descs = [];
      for (const k of order) if (Object.prototype.hasOwnProperty.call(P, k)) descs.push([k, Object.getOwnPropertyDescriptor(P, k)]);
      for (const k of Object.getOwnPropertyNames(P)) {
        if (k === "constructor" || order.includes(k)) continue;
        if (k.startsWith("__rc_")) { descs.push([k, Object.getOwnPropertyDescriptor(P, k)]); continue; }
        if (ffChain.has(k)) { descs.push([k, Object.getOwnPropertyDescriptor(P, k)]); continue; } // an override of an inherited member
        // Firefox has it on a descendant only (copied there above) or nowhere: hidden by deletion.
      }
      const ctor = Object.getOwnPropertyDescriptor(P, "constructor");
      let ok = true;
      for (const k of Object.getOwnPropertyNames(P)) { const d = Object.getOwnPropertyDescriptor(P, k); if (!d.configurable) { ok = false; break; } }
      if (!ok) continue;
      for (const k of Object.getOwnPropertyNames(P)) delete P[k];
      for (const [k, d] of descs) {
        // Firefox's enumerability: methods and accessors are enumerable.
        const m = members.find(x => x[0] === k);
        if (m) d.enumerable = m[3] !== 0;
        if (m && m[1] === "v") { d.writable = false; d.configurable = false; }
        Object.defineProperty(P, k, d);
      }
      if (ctor) Object.defineProperty(P, "constructor", ctor);
    }
    if (only) return;
    // Firefox's constants on the interface objects too.
    for (const [name, , members] of IFACE_TABLE) {
      const C = G[name]; if (typeof C !== "function") continue;
      for (const [k, kind, def] of members) if (kind === "v" && !Object.prototype.hasOwnProperty.call(C, k)) Object.defineProperty(C, k, { value: resolve({}, def, k), enumerable: true });
    }
    // Elements get Firefox's interface for their tag.
    for (const [t, n] of Object.entries(HTML_TAG_IFACES)) if (typeof G[n] === "function") ELEMENT_CLASSES[t] = G[n];
    for (const [t, n] of Object.entries(SVG_TAG_IFACES)) if (typeof G[n] === "function") SVG_ELEMENT_CLASSES[t] = G[n];
    if (typeof G.HTMLDocument === "function" && G.HTMLDocument !== Document) Object.setPrototypeOf(DOC, G.HTMLDocument.prototype);
  }
  // Firefox's shapes for the window's own properties that are not plain
  // non-enumerable values (getter/Setter, enumerable, configurable, writable).
  const WINDOW_SHAPES = "undefined:V,NaN:V,Infinity:V,close:Vecw,stop:Vecw,focus:Vecw,blur:Vecw,open:Vecw,alert:Vecw,confirm:Vecw,prompt:Vecw,print:Vecw,postMessage:Vecw,captureEvents:Vecw,releaseEvents:Vecw,getSelection:Vecw,getComputedStyle:Vecw,matchMedia:Vecw,moveTo:Vecw,moveBy:Vecw,resizeTo:Vecw,resizeBy:Vecw,scroll:Vecw,scrollTo:Vecw,scrollBy:Vecw,getDefaultComputedStyle:Vecw,scrollByLines:Vecw,scrollByPages:Vecw,updateCommands:Vecw,find:Vecw,dump:Vecw,setResizable:Vecw,requestIdleCallback:Vecw,cancelIdleCallback:Vecw,requestAnimationFrame:Vecw,cancelAnimationFrame:Vecw,reportError:Vecw,btoa:Vecw,atob:Vecw,setTimeout:Vecw,clearTimeout:Vecw,setInterval:Vecw,clearInterval:Vecw,queueMicrotask:Vecw,createImageBitmap:Vecw,structuredClone:Vecw,fetch:Vecw,self:GSec,name:GSec,history:Gec,navigation:GSec,customElements:Gec,locationbar:GSec,menubar:GSec,personalbar:GSec,scrollbars:GSec,statusbar:GSec,toolbar:GSec,status:GSec,closed:Gec,event:GSec,frames:GSec,length:GSec,opener:GSec,parent:GSec,frameElement:Gec,navigator:Gec,clientInformation:GSec,external:GSec,screen:GSec,innerWidth:GSec,innerHeight:GSec,scrollX:GSec,pageXOffset:GSec,scrollY:GSec,pageYOffset:GSec,screenLeft:GSec,screenTop:GSec,screenX:GSec,screenY:GSec,outerWidth:GSec,outerHeight:GSec,performance:GSec,mozInnerScreenX:Gec,mozInnerScreenY:Gec,devicePixelRatio:GSec,scrollMaxX:GSec,scrollMaxY:GSec,fullScreen:GSec,ondevicemotion:GSec,ondeviceorientation:GSec,ondeviceorientationabsolute:GSec,InstallTrigger:GSec,visualViewport:GSec,cookieStore:Gec,originAgentCluster:Gec,documentPictureInPicture:Gec,crypto:Gec,onabort:GSec,onblur:GSec,onfocus:GSec,oncancel:GSec,onauxclick:GSec,onbeforeinput:GSec,onbeforematch:GSec,onbeforetoggle:GSec,oncanplay:GSec,oncanplaythrough:GSec,onchange:GSec,onclick:GSec,onclose:GSec,oncontentvisibilityautostatechange:GSec,oncontextlost:GSec,oncontextmenu:GSec,oncommand:GSec,oncontextrestored:GSec,oncopy:GSec,oncuechange:GSec,oncut:GSec,ondblclick:GSec,ondrag:GSec,ondragend:GSec,ondragenter:GSec,ondragexit:GSec,ondragleave:GSec,ondragover:GSec,ondragstart:GSec,ondrop:GSec,ondurationchange:GSec,onemptied:GSec,onended:GSec,onformdata:GSec,oninput:GSec,oninvalid:GSec,onkeydown:GSec,onkeypress:GSec,onkeyup:GSec,onload:GSec,onloadeddata:GSec,onloadedmetadata:GSec,onloadstart:GSec,onmousedown:GSec,onmouseenter:GSec,onmouseleave:GSec,onmousemove:GSec,onmouseout:GSec,onmouseover:GSec,onmouseup:GSec,onwheel:GSec,onpaste:GSec,onpause:GSec,onplay:GSec,onplaying:GSec,onprogress:GSec,onratechange:GSec,onreset:GSec,onresize:GSec,onscroll:GSec,onscrollend:GSec,onsecuritypolicyviolation:GSec,onseeked:GSec,onseeking:GSec,onselect:GSec,onslotchange:GSec,onstalled:GSec,onsubmit:GSec,onsuspend:GSec,ontimeupdate:GSec,onvolumechange:GSec,onwaiting:GSec,onselectstart:GSec,onselectionchange:GSec,ontoggle:GSec,onpointercancel:GSec,onpointerdown:GSec,onpointerup:GSec,onpointermove:GSec,onpointerout:GSec,onpointerover:GSec,onpointerenter:GSec,onpointerleave:GSec,onpointerrawupdate:GSec,ongotpointercapture:GSec,onlostpointercapture:GSec,onmozfullscreenchange:GSec,onmozfullscreenerror:GSec,onanimationcancel:GSec,onanimationend:GSec,onanimationiteration:GSec,onanimationstart:GSec,ontransitioncancel:GSec,ontransitionend:GSec,ontransitionrun:GSec,ontransitionstart:GSec,onwebkitanimationend:GSec,onwebkitanimationiteration:GSec,onwebkitanimationstart:GSec,onwebkittransitionend:GSec,onerror:GSec,pushManager:Gec,speechSynthesis:Gec,onafterprint:GSec,onbeforeprint:GSec,onbeforeunload:GSec,onhashchange:GSec,onlanguagechange:GSec,onmessage:GSec,onmessageerror:GSec,onoffline:GSec,ononline:GSec,onpagehide:GSec,onpagereveal:GSec,onpageshow:GSec,onpageswap:GSec,onpopstate:GSec,onrejectionhandled:GSec,onstorage:GSec,onunhandledrejection:GSec,onunload:GSec,ongamepadconnected:GSec,ongamepaddisconnected:GSec,localStorage:Gec,origin:GSec,crossOriginIsolated:Gec,isSecureContext:Gec,indexedDB:Gec,caches:Gec,scheduler:GSec,trustedTypes:Gec,sessionStorage:Gec,window:Ge,document:Ge,location:GSe,top:Ge";
  // Window members only Firefox has, made when the globals are sealed.
  const WINDOW_EXTRA = {
    captureEvents: [0, () => {}], releaseEvents: [0, () => {}], moveBy: [2, () => {}], resizeBy: [2, () => {}],
    getDefaultComputedStyle: [1, (el, p) => G.getComputedStyle(el, p)], scrollByLines: [1, n => G.scrollBy(0, 19 * (Number(n) || 0))],
    scrollByPages: [1, n => G.scrollBy(0, G.innerHeight * (Number(n) || 0))], updateCommands: [1, () => {}], find: [0, () => false],
    dump: [1, () => {}], setResizable: [1, () => {}],
    createImageBitmap: [1, createImageBitmap],
  };
  const WINDOW_ATTRS = {
    event: () => CURRENT_EVENT, clientInformation: () => G.navigator, external: () => EXTERNAL,
    mozInnerScreenX: () => G.screenX || 0, mozInnerScreenY: () => G.screenY || 0,
    scrollMaxX: () => Math.max(0, (DOC.documentElement ? DOC.documentElement.scrollWidth : 0) - G.innerWidth),
    scrollMaxY: () => Math.max(0, (DOC.documentElement ? DOC.documentElement.scrollHeight : 0) - G.innerHeight),
    fullScreen: () => false, originAgentCluster: () => false, trustedTypes: () => TRUSTED_TYPES,
  };
  const EXTERNAL = { AddSearchProvider() {}, IsSearchProviderInstalled() { return 0; } };
  function shapeWindow() {
    const named = (f, n) => { Object.defineProperty(f, "name", { value: n, configurable: true }); return f; };
    for (const ent of WINDOW_SHAPES.split(",")) {
      const i = ent.lastIndexOf(":"), k = ent.slice(0, i), shape = ent.slice(i + 1);
      const getter = shape[0] === "G", setter = shape.includes("S"), en = shape.includes("e"), conf = shape.includes("c") || H.isWorker, wr = shape.includes("w");
      let d = Object.getOwnPropertyDescriptor(G, k);
      if (!d) {
        if (WINDOW_EXTRA[k]) {
          const [len, f] = WINDOW_EXTRA[k];
          const fn = named(function (...a) { return f(...a); }, k);
          Object.defineProperty(fn, "length", { value: len, configurable: true });
          d = { value: fn, writable: true, enumerable: true, configurable: true };
        } else if (k.startsWith("on")) d = { value: null, writable: true, enumerable: true, configurable: true };
        else if (WINDOW_ATTRS[k]) d = { get: WINDOW_ATTRS[k], configurable: true };
        else continue;
      }
      try {
        if (getter) {
          let get = d.get, set = d.set;
          if (!get) {
            let v = d.value;
            get = () => v;
            if (setter) set = x => { v = x; };
          } else if (setter && !set) {
            // [Replaceable]: assigning replaces the property.
            set = x => { Object.defineProperty(G, k, { value: x, writable: true, enumerable: true, configurable: true }); };
          }
          if (k === "location") set = x => { G.location.href = x; };
          named(get, "get " + k);
          if (set) named(set, "set " + k);
          Object.defineProperty(G, k, { get, set: setter ? set : undefined, enumerable: en, configurable: conf });
        } else {
          Object.defineProperty(G, k, { value: d.get ? d.get.call(G) : d.value, writable: wr, enumerable: en, configurable: conf });
        }
      } catch (e) {}
    }
  }
  // Another engine's identity: drop what only Firefox has, and add what
  // sites look for to recognise the browser named in the user agent.
  function shapeIdentity() {
    const proto = Object.getPrototypeOf(G.navigator);
    for (const k of ["oscpu", "buildID", "mozGetUserMedia", "taintEnabled", "userAgentData"]) { delete G.navigator[k]; delete proto[k]; }
    for (const k of ["mozInnerScreenX", "mozInnerScreenY", "InstallTrigger", "getDefaultComputedStyle", "updateCommands", "scrollByLines", "scrollByPages", "dump", "setResizable"]) delete G[k];
    if (FAMILY !== "chromium") return;
    const brands = FP[8].split(",").map(b => { const i = b.lastIndexOf("/"); return { brand: b.slice(0, i), version: b.slice(i + 1) }; });
    const low = { brands, mobile: FP[10] === "1", platform: FP[9] };
    const full = b => ({ brand: b.brand, version: b.version + ".0.0.0" });
    const high = {
      architecture: low.mobile ? "" : "x86", bitness: low.mobile ? "" : "64", model: low.mobile ? "K" : "", wow64: false, formFactors: [low.mobile ? "Mobile" : "Desktop"],
      platformVersion: low.platform === "Windows" ? "10.0.0" : low.mobile ? "10" : "", uaFullVersion: brands[0].version + ".0.0.0", fullVersionList: brands.map(full),
    };
    class NavigatorUAData {
      get brands() { return low.brands.map(b => ({ ...b })); }
      get mobile() { return low.mobile; }
      get platform() { return low.platform; }
      toJSON() { return { brands: this.brands, mobile: low.mobile, platform: low.platform }; }
      getHighEntropyValues(hints) {
        if (hints == null || typeof hints[Symbol.iterator] !== "function") return Promise.reject(new TypeError("The provided value cannot be converted to a sequence."));
        const out = this.toJSON();
        for (const h of hints) if (h in high) out[h] = high[h];
        return Promise.resolve(out);
      }
    }
    const data = new NavigatorUAData();
    const hide = (k, value) => Object.defineProperty(G, k, { value, writable: true, enumerable: false, configurable: true });
    hide("NavigatorUAData", NavigatorUAData);
    Object.defineProperty(proto, "userAgentData", { get() { return data; }, enumerable: true, configurable: true });
    const t0 = Date.now() / 1000;
    Object.defineProperty(G, "chrome", { value: {
      app: { isInstalled: false, getDetails() { return null; }, getIsInstalled() { return false; }, runningState() { return "cannot_run"; } },
      csi() { return { startE: t0 * 1000, onloadT: t0 * 1000, pageT: Date.now() - t0 * 1000, tran: 15 }; },
      loadTimes() { return { requestTime: t0, startLoadTime: t0, commitLoadTime: t0, finishDocumentLoadTime: t0, finishLoadTime: t0, firstPaintTime: t0, navigationType: "Other", wasFetchedViaSpdy: false, connectionInfo: "http/1.1" }; },
    }, writable: true, enumerable: true, configurable: false });
    markNatives(G.chrome);
  }
  H.hookSealNatives = function () {
    delete H.hookSealNatives;
    // Globals Firefox does not expose (SharedArrayBuffer only exists in
    // cross-origin isolated pages there) and newer engine proposals.
    for (const n of ["AudioTrack", "AudioTrackList", "VideoTrack", "VideoTrackList", "External", "MutationEvent",
      "PerformanceLongTaskTiming", "Report", "TouchEvent", "SharedArrayBuffer"]) delete G[n];
    for (const k of ["immutable", "sliceToImmutable", "transferToImmutable"]) delete ArrayBuffer.prototype[k];
    defineWebIdlConstants();
    shapeInterfaces();
    SHAPED = true;
    shapeWindow();
    if (!GECKO) shapeIdentity();
    lazyGl();
    lazyGpu();
    lazyXr();
    PLATFORM_GLOBALS = Reflect.ownKeys(G).filter(k => typeof k === "string" && !k.startsWith("__rc"));
    markNatives(G);
    markNatives(IS_TRUSTED);
    for (const n of ["document", "navigator", "location", "history", "screen", "performance", "localStorage", "sessionStorage",
      "crypto", "console", "CSS", "customElements", "visualViewport", "Intl", "caches", "speechSynthesis", "trustedTypes"]) {
      let o; try { o = G[n]; } catch (e) { continue; }
      markNatives(o);
    }
    try { Object.defineProperty(G, Symbol.toStringTag, { value: "Window", configurable: true, writable: false, enumerable: false }); } catch (e) {}
  };
})();
