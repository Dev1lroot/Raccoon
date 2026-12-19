// SPDX-License-Identifier: AGPL-3.0-or-later
// Raccoon's Web API layer. It runs inside each page's sandboxed QuickJS
// runtime, on top of the native `__rc` host object, which only exposes
// operations on node ids of this page's own document.
(function () {
  "use strict";
  const H = globalThis.__rc;
  delete globalThis.__rc;
  const G = globalThis;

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
    const o = G.document.__rc_focus;
    if (o === el) return;
    G.document.__rc_focus = el;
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
      const up = x => x.parentNode || (x === G.document ? G : EVENT_PARENT.get(x) || null);
      let n = up(this);
      while (n) { path.push(n); n = up(n); }
      ev.__rc_path = [this, ...path];
      ev.__rc_phase = 1;
      for (let i = path.length - 1; i >= 0 && !ev.__rc_stop; i--) invoke(path[i], ev, true);
      ev.__rc_phase = 2;
      if (!ev.__rc_stop) invoke(this, ev, true, true);
      if (!ev.__rc_stop) invoke(this, ev, false, true);
      if (ev.__rc_bubbles) { ev.__rc_phase = 3; for (let i = 0; i < path.length && !ev.__rc_stop; i++) invoke(path[i], ev, false); }
      ev.__rc_phase = 0; ev.__rc_ct = null; ev.__rc_path = null; ev.__rc_disp = false;
      return !ev.defaultPrevented;
    }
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
      const h = target["on" + ev.type];
      if (typeof h === "function" && !(capture && atTarget)) {
        try { if (h.call(target, ev) === false) ev.preventDefault(); } catch (err) { reportError(err); }
      }
    }
  }
  function reportError(err) {
    try { H.log(2, (err && err.stack) ? String(err) + "\n" + err.stack : String(err)); } catch (e) {}
  }

  // ---------------------------------------------------------------------
  // Nodes
  // ---------------------------------------------------------------------
  const WRAP = new Map();
  function wrap(id) {
    if (id === null || id === undefined || id < 0) return null;
    let w = WRAP.get(id);
    if (w) return w;
    const t = H.nodeType(id);
    if (t === 9) return G.document;
    if (t === 1) {
      const name = H.nodeName(id);
      const def = CE.get(name);
      if (def) return upgrade(id, def);
      const C = ELEMENT_CLASSES[name] || (H.isSvg(id) ? SVGElement : HTMLElement);
      w = Object.create(C.prototype);
    } else if (t === 3) w = Object.create(Text.prototype);
    else if (t === 8) w = Object.create(Comment.prototype);
    else if (t === 11) w = Object.create(DocumentFragment.prototype);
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
    return G.document.createTextNode(String(x));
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
    get ownerDocument() { return G.document; }
    get isConnected() { return H.connected(this.__rc_id); }
    get textContent() { return H.text(this.__rc_id); }
    set textContent(v) {
      const t = this.nodeType;
      // On Text/Comment nodes this replaces the data (DOM §4.4): a
      // characterData mutation, which e.g. Polymer's microtask queue uses.
      if (t === 3 || t === 8) { H.setText(this.__rc_id, v == null ? "" : String(v)); changed("characterData", this); return; }
      H.setText(this.__rc_id, v == null ? "" : String(v)); changed("childList", this);
    }
    get nodeValue() { const t = this.nodeType; return t === 3 || t === 8 ? H.text(this.__rc_id) : null; }
    set nodeValue(v) { const t = this.nodeType; if (t === 3 || t === 8) { H.setText(this.__rc_id, String(v)); changed("characterData", this); } }
    hasChildNodes() { return H.children(this.__rc_id).length > 0; }
    getRootNode() { let n = this; while (n.parentNode) n = n.parentNode; return n; }
    contains(o) { return !!o && H.contains(this.__rc_id, idOf(o)); }
    appendChild(c) { return this.insertBefore(c, null); }
    insertBefore(c, ref) {
      if (c instanceof DocumentFragment) { for (const k of c.childNodes) this.insertBefore(k, ref); return c; }
      if (!H.insert(this.__rc_id, idOf(c), ref ? idOf(ref) : -1)) throw new DOMException("HierarchyRequestError", "HierarchyRequestError");
      afterInsert(c);
      changed("childList", this, { added: c });
      return c;
    }
    removeChild(c) { const was = CE.size && c.isConnected; H.remove(idOf(c)); if (was) ceConnected(c, false); changed("childList", this, { removed: c }); return c; }
    replaceChild(n, o) { this.insertBefore(n, o); this.removeChild(o); return o; }
    cloneNode(deep) {
      const c = wrap(H.clone(this.__rc_id, !!deep));
      if (deep) cloneTemplateContents(this, c);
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
    replaceChildren(...n) { for (const c of this.childNodes) this.removeChild(c); this.append(...n); },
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
    splitText(o) { const d = this.data; this.data = d.slice(0, o); const t = G.document.createTextNode(d.slice(o)); this.after(t); return t; }
  }
  class Comment extends CharacterData { constructor(s) { super(); return wrap(H.createComment(String(s || ""))); } }
  class DocumentFragment extends Node {
    constructor() { super(); return wrap(H.createFragment()); }
    getElementById(id) { const r = H.query(this.__rc_id, "#" + CSS.escape(String(id)), true); return r && r.length ? wrap(r[0]) : null; }
  }
  mixin(DocumentFragment, parentMixin);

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

  function parseStyle(text) {
    const out = new Map();
    for (const part of String(text || "").split(";")) {
      const i = part.indexOf(":");
      if (i < 0) continue;
      const k = part.slice(0, i).trim().toLowerCase();
      const v = part.slice(i + 1).trim();
      if (k) out.set(k, v);
    }
    return out;
  }
  class CSSStyleDeclaration {
    constructor(el) { this.__rc_el = el; }
    __rc_map() { return parseStyle(this.__rc_el ? this.__rc_el.getAttribute("style") : ""); }
    __rc_save(m) { if (!this.__rc_el) return; const s = [...m].map(([k, v]) => k + ": " + v).join("; "); if (s) this.__rc_el.setAttribute("style", s); else this.__rc_el.removeAttribute("style"); }
    getPropertyValue(p) { const v = this.__rc_map().get(String(p).toLowerCase()); return v === undefined ? "" : v.replace(/\s*!important$/, ""); }
    getPropertyPriority(p) { const v = this.__rc_map().get(String(p).toLowerCase()); return v && /!important$/.test(v) ? "important" : ""; }
    setProperty(p, v, prio) {
      p = String(p); if (!p.startsWith("--")) p = p.toLowerCase();
      const m = this.__rc_map();
      if (v === null || v === undefined || v === "") m.delete(p); else m.set(p, String(v) + (prio === "important" ? " !important" : ""));
      this.__rc_save(m);
    }
    removeProperty(p) { const m = this.__rc_map(); const old = m.get(p) || ""; m.delete(p); this.__rc_save(m); return old; }
    get cssText() { return this.__rc_el ? this.__rc_el.getAttribute("style") || "" : ""; }
    set cssText(v) { if (this.__rc_el) { if (v) this.__rc_el.setAttribute("style", String(v)); else this.__rc_el.removeAttribute("style"); } }
    get length() { return this.__rc_map().size; }
    item(i) { return [...this.__rc_map().keys()][i] || ""; }
  }
  const styleProxy = el => new Proxy(new CSSStyleDeclaration(el), {
    get(t, k) {
      if (typeof k !== "string" || k in t) { const v = t[k]; return typeof v === "function" ? v.bind(t) : v; }
      return t.getPropertyValue(k.startsWith("--") ? k : camelToKebab(k.replace(/^css(?=[A-Z])/, "")));
    },
    set(t, k, v) {
      if (typeof k !== "string" || k in t) { t[k] = v; return true; }
      t.setProperty(k.startsWith("--") ? k : camelToKebab(k.replace(/^css(?=[A-Z])/, "")), v);
      return true;
    },
  });
  const datasetProxy = el => new Proxy({}, {
    get(_, k) { if (typeof k !== "string") return undefined; const v = el.getAttribute("data-" + camelToKebab(k)); return v === null ? undefined : v; },
    set(_, k, v) { el.setAttribute("data-" + camelToKebab(k), String(v)); return true; },
    deleteProperty(_, k) { el.removeAttribute("data-" + camelToKebab(k)); return true; },
    has(_, k) { return el.hasAttribute("data-" + camelToKebab(String(k))); },
    ownKeys() { return el.getAttributeNames().filter(n => n.startsWith("data-")).map(n => kebabToCamel(n.slice(5))); },
    getOwnPropertyDescriptor(_, k) { const v = el.getAttribute("data-" + camelToKebab(String(k))); return v === null ? undefined : { value: v, enumerable: true, configurable: true, writable: true }; },
  });

  class Attr { constructor(el, name, value) { this.ownerElement = el; this.name = name; this.localName = name; this.__rc_value = value; } get value() { return this.__rc_value; } set value(v) { this.ownerElement.setAttribute(this.name, v); this.__rc_value = v; } get nodeValue() { return this.__rc_value; } }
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
    set innerHTML(v) { H.setHTML(this.__rc_id, String(v == null ? "" : v)); afterInsert(this, true); changed("childList", this); }
    get outerHTML() { return H.html(this.__rc_id, true); }
    set outerHTML(v) { const p = this.parentNode; if (!p) return; const t = G.document.createElement("template"); t.innerHTML = v; const f = t.content; p.insertBefore(f, this); this.remove(); }
    insertAdjacentHTML(pos, html) {
      const t = G.document.createElement("template"); t.innerHTML = html; const frag = t.content;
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
    insertAdjacentText(pos, text) { this.insertAdjacentElement(pos, G.document.createTextNode(text)); }
    get nextElementSibling() { return wrap(H.sibling(this.__rc_id, 1, true)); }
    get previousElementSibling() { return wrap(H.sibling(this.__rc_id, -1, true)); }
    matches(s) { const r = H.matches(this.__rc_id, String(s)); if (r === null) throw new DOMException(qsContext(this, "matches") + ": '" + s + "' is not a valid selector", "SyntaxError"); return r; }
    webkitMatchesSelector(s) { return this.matches(s); }
    closest(s) { let n = this; while (n && n.nodeType === 1) { if (n.matches(s)) return n; n = n.parentNode; } return null; }
    getBoundingClientRect() { const r = H.rect(this.__rc_id); return new DOMRect(r[0] - G.scrollX, r[1] - G.scrollY, r[2], r[3]); }
    getClientRects() { const r = this.getBoundingClientRect(); return r.width || r.height ? [r] : []; }
    get offsetWidth() { return Math.round(H.rect(this.__rc_id)[2]); }
    get offsetHeight() { return Math.round(H.rect(this.__rc_id)[3]); }
    get offsetLeft() { return Math.round(H.rect(this.__rc_id)[0]); }
    get offsetTop() { return Math.round(H.rect(this.__rc_id)[1]); }
    get offsetParent() { return this.parentElement; }
    get clientWidth() { return this.offsetWidth; }
    get clientHeight() { return this.offsetHeight; }
    get clientLeft() { return 0; }
    get clientTop() { return 0; }
    get scrollWidth() { return this.offsetWidth; }
    get scrollHeight() { return this.offsetHeight; }
    get scrollTop() { return 0; } set scrollTop(v) {}
    get scrollLeft() { return 0; } set scrollLeft(v) {}
    scrollIntoView() { H.scrollTo(H.rect(this.__rc_id)[1]); ioSchedule(0); }
    scrollTo() {} scrollBy() {} scroll() {}
    focus() { if (G.document.__rc_focus !== this) { H.setFocus(this.__rc_id); focusTo(this); } }
    blur() { if (G.document.__rc_focus === this) { H.setFocus(-1); focusTo(null); } }
    click() { this.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true })); }
    attachShadow() { const f = G.document.createDocumentFragment(); this.shadowRoot = null; return f; }
    animate() { return { finished: Promise.resolve(), cancel() {}, play() {}, pause() {}, finish() {}, addEventListener() {}, onfinish: null }; }
    getAnimations() { return []; }
    requestFullscreen() { return Promise.reject(new Error("not supported")); }
    setPointerCapture() {} releasePointerCapture() {} hasPointerCapture() { return false; }
    get slot() { return ""; }
    get assignedSlot() { return null; }
  }
  mixin(Element, childMixin);
  mixin(Element, parentMixin);

  // Reflected HTML attributes.
  const reflect = (C, props) => { for (const p of props) { const a = p.toLowerCase(); Object.defineProperty(C.prototype, p, { get() { const v = this.getAttribute(a); return v === null ? "" : v; }, set(v) { this.setAttribute(a, v); }, configurable: true }); } };
  const reflectBool = (C, props) => { for (const p of props) { const a = p.toLowerCase(); Object.defineProperty(C.prototype, p, { get() { return this.hasAttribute(a); }, set(v) { if (v) this.setAttribute(a, ""); else this.removeAttribute(a); }, configurable: true }); } };
  const reflectUrl = (C, props) => { for (const p of props) { const a = p.toLowerCase(); Object.defineProperty(C.prototype, p, { get() { const v = this.getAttribute(a); if (v === null) return ""; try { return new URL(v, G.document.baseURI).href; } catch (e) { return v; } }, set(v) { this.setAttribute(a, v); }, configurable: true }); } };

  // Custom elements.
  const CE = new Map(), CE_BY_CTOR = new Map(), CE_WAIT = new Map();
  let UPGRADING = -1;
  // The wrapper being upgraded: scripts may already hold it, so it keeps
  // its identity (only its prototype changes), as in browsers.
  let UPGRADE_OBJ = null;
  function upgrade(id, def) {
    UPGRADING = id;
    UPGRADE_OBJ = WRAP.get(id) || null;
    let el;
    try { el = new def.C(); }
    catch (e) { reportError(e); el = null; }
    UPGRADING = -1;
    UPGRADE_OBJ = null;
    if (!el || el.__rc_id !== id) { el = WRAP.get(id) || Object.create(def.C.prototype); Object.setPrototypeOf(el, def.C.prototype); el.__rc_id = id; }
    WRAP.set(id, el);
    return el;
  }
  function ceCall(el, cb, ...args) {
    const f = el && el[cb];
    if (typeof f === "function") { try { f.apply(el, args); } catch (e) { reportError(e); } }
  }
  function ceConnected(node, on) {
    const ids = node.nodeType === 1 ? [node.__rc_id] : [];
    if (node.nodeType === 1 || node.nodeType === 11) ids.push(...H.descendantElements(node.__rc_id));
    for (const id of ids) {
      if (!CE.has(H.nodeName(id))) continue;
      ceCall(wrap(id), on ? "connectedCallback" : "disconnectedCallback");
    }
  }

  class HTMLElement extends Element {
    constructor() {
      super();
      if (UPGRADING >= 0 && UPGRADE_OBJ) {
        const old = UPGRADE_OBJ;
        UPGRADE_OBJ = null; UPGRADING = -1;
        Object.setPrototypeOf(old, new.target.prototype);
        return old;
      }
      if (UPGRADING >= 0) { this.__rc_id = UPGRADING; UPGRADING = -1; }
      else {
        const name = CE_BY_CTOR.get(new.target);
        if (!name) throw new TypeError("Illegal constructor");
        this.__rc_id = H.createElement(name, false);
      }
      WRAP.set(this.__rc_id, this);
    }
    attachInternals() { return { setFormValue() {}, setValidity() {}, states: new Set(), form: null, labels: [], checkValidity: () => true, reportValidity: () => true }; }
    get title() { return this.getAttribute("title") || ""; } set title(v) { this.setAttribute("title", v); }
    get lang() { return this.getAttribute("lang") || ""; } set lang(v) { this.setAttribute("lang", v); }
    get dir() { return this.getAttribute("dir") || ""; } set dir(v) { this.setAttribute("dir", v); }
    get hidden() { return this.hasAttribute("hidden"); } set hidden(v) { if (v) this.setAttribute("hidden", ""); else this.removeAttribute("hidden"); }
    get tabIndex() { return parseInt(this.getAttribute("tabindex") || "-1", 10); } set tabIndex(v) { this.setAttribute("tabindex", v); }
    get innerText() { return this.textContent; } set innerText(v) { this.textContent = v; }
    get outerText() { return this.textContent; }
    get contentEditable() { return this.getAttribute("contenteditable") || "inherit"; } set contentEditable(v) { this.setAttribute("contenteditable", v); }
    get isContentEditable() { return this.hasAttribute("contenteditable"); }
    get draggable() { return this.getAttribute("draggable") === "true"; } set draggable(v) { this.setAttribute("draggable", String(!!v)); }
    get accessKey() { return ""; }
    get inert() { return this.hasAttribute("inert"); } set inert(v) { if (v) this.setAttribute("inert", ""); else this.removeAttribute("inert"); }
    get popover() { return this.getAttribute("popover"); } set popover(v) { this.setAttribute("popover", v); }
    showPopover() {} hidePopover() {} togglePopover() {}
  }
  class SVGElement extends Element {
    get className() { const v = this.getAttribute("class") || ""; return { baseVal: v, animVal: v }; }
    set className(v) { this.setAttribute("class", v); }
    getBBox() { const r = H.rect(this.__rc_id); return new DOMRect(0, 0, r[2], r[3]); }
    get ownerSVGElement() { return this.closest("svg"); }
  }
  class HTMLAnchorElement extends HTMLElement {
    get href() { const v = this.getAttribute("href"); if (v === null) return ""; try { return new URL(v, G.document.baseURI).href; } catch (e) { return v; } }
    set href(v) { this.setAttribute("href", v); }
    get __rc_u() { try { return new URL(this.href); } catch (e) { return null; } }
    get protocol() { const u = this.__rc_u; return u ? u.protocol : ":"; }
    get host() { const u = this.__rc_u; return u ? u.host : ""; }
    get hostname() { const u = this.__rc_u; return u ? u.hostname : ""; }
    get port() { const u = this.__rc_u; return u ? u.port : ""; }
    get pathname() { const u = this.__rc_u; return u ? u.pathname : ""; }
    get search() { const u = this.__rc_u; return u ? u.search : ""; }
    get hash() { const u = this.__rc_u; return u ? u.hash : ""; }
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
  class HTMLLinkElement extends HTMLElement { get relList() { return new DOMTokenList(this, "rel"); } get sheet() { return null; } }
  reflectUrl(HTMLLinkElement, ["href"]);
  reflect(HTMLLinkElement, ["rel", "media", "type", "as", "crossOrigin", "integrity", "sizes", "hreflang"]);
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
      else if (ADOPTED.includes(this)) syncAdopted();
    }
  }
  function syncAdopted() { H.setAdoptedCss(ADOPTED.map(s => s.__rc_rules.join("\n")).join("\n")); }
  class HTMLStyleElement extends HTMLElement {
    get sheet() {
      if (!this.isConnected) return null;
      let s = SHEETS.get(this);
      if (!s) { s = new CSSStyleSheet(); s.__rc_owner = this; SHEETS.set(this, s); }
      return s;
    }
  }
  reflect(HTMLStyleElement, ["media", "type"]);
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
      if (TEMPLATE_CONTENT.has(a[i]) && !a[i].firstChild) TEMPLATE_CONTENT.set(b[i], a[i].content.cloneNode(true));
    }
  }
  class HTMLTemplateElement extends HTMLElement {
    get content() {
      let f = TEMPLATE_CONTENT.get(this);
      const kids = this.childNodes;
      if (!f || kids.length) {
        if (!f) { f = G.document.createDocumentFragment(); TEMPLATE_CONTENT.set(this, f); }
        else if (kids.length) while (f.firstChild) f.removeChild(f.firstChild);
        for (const c of Array.from(kids)) f.appendChild(c);
      }
      return f;
    }
    cloneNode(deep) {
      const c = wrap(H.clone(this.__rc_id, false));
      if (deep) TEMPLATE_CONTENT.set(c, this.content.cloneNode(true));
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
  class HTMLInputElement extends HTMLElement {
    get value() { const v = H.formValue(this.__rc_id); return v === null ? (this.getAttribute("value") || "") : v; }
    set value(v) { H.setFormValue(this.__rc_id, String(v)); }
    get checked() { const c = H.formChecked(this.__rc_id); return c === null ? this.hasAttribute("checked") : c; }
    set checked(v) { H.setFormChecked(this.__rc_id, !!v); }
    get defaultValue() { return this.getAttribute("value") || ""; } set defaultValue(v) { this.setAttribute("value", v); }
    get defaultChecked() { return this.hasAttribute("checked"); }
    get type() { return (this.getAttribute("type") || "text").toLowerCase(); } set type(v) { this.setAttribute("type", v); }
    get form() { return this.closest("form"); }
    get validity() { return { valid: true, valueMissing: false }; }
    checkValidity() { return true; } reportValidity() { return true; } setCustomValidity() {}
    select() {} setSelectionRange() {}
    get selectionStart() { return this.value.length; } get selectionEnd() { return this.value.length; }
    get labels() { return []; }
  }
  reflect(HTMLInputElement, ["name", "placeholder", "autocomplete", "pattern", "min", "max", "step", "accept", "inputMode", "enterKeyHint"]);
  reflectBool(HTMLInputElement, ["disabled", "required", "readOnly", "multiple", "autofocus"]);
  class HTMLTextAreaElement extends HTMLInputElement { get type() { return "textarea"; } }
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
  reflect(HTMLSelectElement, ["name"]);
  reflectBool(HTMLSelectElement, ["disabled", "multiple", "required"]);
  class HTMLOptionElement extends HTMLElement {
    get value() { const v = this.getAttribute("value"); return v === null ? this.textContent.trim() : v; } set value(v) { this.setAttribute("value", v); }
    get text() { return this.textContent; }
    get selected() { return this.hasAttribute("selected"); } set selected(v) { if (v) this.setAttribute("selected", ""); else this.removeAttribute("selected"); }
  }
  class HTMLFormElement extends HTMLElement {
    get elements() { return this.querySelectorAll("input,select,textarea,button"); }
    submit() { H.navigate(this.action || G.location.href, false); }
    requestSubmit() { if (this.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }))) this.submit(); }
    reset() {}
    checkValidity() { return true; } reportValidity() { return true; }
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
    const doc = G.document.implementation.createHTMLDocument("");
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
      origin: G.location.origin, ancestorOrigins: [G.location.origin], toString() { return "about:blank"; }, assign() {}, replace() {}, reload() {} });
    // The frame's own Function.prototype.toString must also see built-ins.
    const t = function toString() { return nativeToString.call(this); };
    NATIVE.add(t);
    try { Object.defineProperty(w.Function.prototype, "toString", { value: t, writable: true, configurable: true, enumerable: false }); } catch (e) {}
    try { Object.defineProperty(w, Symbol.toStringTag, { value: "Window", configurable: true }); } catch (e) {}
    return w;
  }
  class HTMLIFrameElement extends HTMLElement {
    get contentWindow() {
      if (!this.isConnected) return null;
      const src = (this.getAttribute("src") || "").trim();
      if (src && src !== "about:blank") return null;
      return frameWindow(this);
    }
    get contentDocument() { const w = this.contentWindow; return w ? w.document : null; }
  }
  reflectUrl(HTMLIFrameElement, ["src"]);
  // Canvas: a 2D context that accepts drawing calls but does not draw yet,
  // so pages that draw decorations keep working. WebGL is unavailable.
  function make2d(canvas) {
    const state = { fillStyle: "#000000", strokeStyle: "#000000", lineWidth: 1, font: "10px sans-serif", globalAlpha: 1, textAlign: "start", textBaseline: "alphabetic", globalCompositeOperation: "source-over", lineCap: "butt", lineJoin: "miter", shadowBlur: 0, shadowColor: "rgba(0, 0, 0, 0)", imageSmoothingEnabled: true, filter: "none" };
    const gradient = () => ({ addColorStop() {} });
    const base = {
      canvas,
      measureText: t => { const size = parseFloat(/(\d+(?:\.\d+)?)px/.exec(state.font) ? /(\d+(?:\.\d+)?)px/.exec(state.font)[1] : 10); const w = String(t).length * size * 0.5; return { width: w, actualBoundingBoxAscent: size * 0.8, actualBoundingBoxDescent: size * 0.2, actualBoundingBoxLeft: 0, actualBoundingBoxRight: w, fontBoundingBoxAscent: size * 0.8, fontBoundingBoxDescent: size * 0.2 }; },
      createLinearGradient: gradient, createRadialGradient: gradient, createConicGradient: gradient,
      createPattern: () => ({ setTransform() {} }),
      getImageData: (x, y, w, h) => ({ width: w, height: h, data: new Uint8ClampedArray(Math.max(0, w * h * 4)) }),
      createImageData: (w, h) => ({ width: w, height: h, data: new Uint8ClampedArray(Math.max(0, w * h * 4)) }),
      getTransform: () => ({ a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }),
      getLineDash: () => [], isPointInPath: () => false, isPointInStroke: () => false,
      getContextAttributes: () => ({ alpha: true }),
    };
    return new Proxy(base, {
      get(t, k) { if (k in t) return t[k]; if (k in state) return state[k]; return typeof k === "string" ? () => {} : undefined; },
      set(t, k, v) { state[k] = v; return true; },
    });
  }
  const CTX2D = new WeakMap();
  class HTMLCanvasElement extends HTMLElement {
    getContext(kind) {
      if (kind !== "2d") return null;
      let c = CTX2D.get(this); if (!c) { c = make2d(this); CTX2D.set(this, c); }
      return c;
    }
    toBlob(cb) { setTimeout(() => cb && cb(null), 0); }
    captureStream() { return null; }
    transferControlToOffscreen() { throw new DOMException("not supported", "NotSupportedError"); }
    toDataURL() { return "data:,"; }
    get width() { return parseInt(this.getAttribute("width") || "300", 10); } set width(v) { this.setAttribute("width", v); }
    get height() { return parseInt(this.getAttribute("height") || "150", 10); } set height(v) { this.setAttribute("height", v); }
  }
  // Media elements: the real implementation (js/media.js) is evaluated the
  // first time a page uses one, so pages without media don't carry it.
  class HTMLMediaElement extends HTMLElement {}
  let MEDIA = null, mediaLoading = false;
  const NATIVE = new WeakSet();
  const realToString = Function.prototype.toString;
  const nativeToString = function toString() {
    if (NATIVE.has(this)) return "function " + (typeof this.name === "string" ? this.name.replace(/^[gs]et /, "") : "") + "() {\n    [native code]\n}";
    return realToString.call(this);
  };
  NATIVE.add(nativeToString);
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
    return MEDIA;
  }
  const MEDIA_PROPS = ["src", "srcObject", "currentSrc", "currentTime", "duration", "paused", "ended", "seeking", "readyState",
    "networkState", "volume", "muted", "defaultMuted", "playbackRate", "defaultPlaybackRate", "buffered", "seekable", "played",
    "error", "autoplay", "loop", "controls", "preload", "crossOrigin", "textTracks", "preservesPitch", "sinkId", "mediaKeys",
    "disableRemotePlayback", "remote", "controlsList"];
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
    show() { this.open = true; } showModal() { this.open = true; } close(r) { this.open = false; this.returnValue = r || ""; this.dispatchEvent(new Event("close")); }
  }
  class HTMLDetailsElement extends HTMLElement { get open() { return this.hasAttribute("open"); } set open(v) { if (v) this.setAttribute("open", ""); else this.removeAttribute("open"); } }
  class HTMLBodyElement extends HTMLElement {}
  class HTMLHeadElement extends HTMLElement {}
  class HTMLHtmlElement extends HTMLElement {}
  class HTMLDivElement extends HTMLElement {}
  class HTMLSpanElement extends HTMLElement {}
  class HTMLParagraphElement extends HTMLElement {}
  class HTMLMetaElement extends HTMLElement { get content() { return this.getAttribute("content") || ""; } set content(v) { this.setAttribute("content", v); } get name() { return this.getAttribute("name") || ""; } set name(v) { this.setAttribute("name", v); } get httpEquiv() { return this.getAttribute("http-equiv") || ""; } set httpEquiv(v) { this.setAttribute("http-equiv", v); } }
  class HTMLLabelElement extends HTMLElement { get htmlFor() { return this.getAttribute("for") || ""; } set htmlFor(v) { this.setAttribute("for", v); } get control() { const f = this.htmlFor; return f ? G.document.getElementById(f) : this.querySelector("input,select,textarea"); } }
  class HTMLUListElement extends HTMLElement {}
  class HTMLOListElement extends HTMLElement {}
  class HTMLLIElement extends HTMLElement {}
  class HTMLTableElement extends HTMLElement { get rows() { return this.querySelectorAll("tr"); } get tBodies() { return this.querySelectorAll("tbody"); } }
  class HTMLTableRowElement extends HTMLElement { get cells() { return this.querySelectorAll("td,th"); } }
  class HTMLTableCellElement extends HTMLElement {}
  class HTMLHeadingElement extends HTMLElement {}
  class HTMLPreElement extends HTMLElement {}
  class HTMLBRElement extends HTMLElement {}
  class HTMLHRElement extends HTMLElement {}
  class HTMLUnknownElement extends HTMLElement {}
  class HTMLSlotElement extends HTMLElement { assignedNodes() { return []; } assignedElements() { return []; } }
  class HTMLTimeElement extends HTMLElement { get dateTime() { return this.getAttribute("datetime") || ""; } set dateTime(v) { this.setAttribute("datetime", v); } }
  class HTMLVideoElement extends HTMLMediaElement {}
  lazyMembers(HTMLVideoElement, ["videoWidth", "videoHeight", "poster", "playsInline", "disablePictureInPicture"],
    ["getVideoPlaybackQuality", "requestVideoFrameCallback", "cancelVideoFrameCallback", "requestPictureInPicture"]);
  class HTMLAudioElement extends HTMLMediaElement {}
  class HTMLPictureElement extends HTMLElement {}
  class HTMLSourceElement extends HTMLElement {}
  class HTMLObjectElement extends HTMLElement {}
  class HTMLEmbedElement extends HTMLElement {}
  class HTMLTitleElement extends HTMLElement { get text() { return this.textContent; } set text(v) { this.textContent = v; } }

  const ELEMENT_CLASSES = {
    a: HTMLAnchorElement, area: HTMLAnchorElement, img: HTMLImageElement, script: HTMLScriptElement, link: HTMLLinkElement,
    style: HTMLStyleElement, template: HTMLTemplateElement, input: HTMLInputElement, textarea: HTMLTextAreaElement,
    button: HTMLButtonElement, select: HTMLSelectElement, option: HTMLOptionElement, form: HTMLFormElement,
    iframe: HTMLIFrameElement, canvas: HTMLCanvasElement, video: HTMLVideoElement, audio: HTMLAudioElement,
    dialog: HTMLDialogElement, details: HTMLDetailsElement, body: HTMLBodyElement, head: HTMLHeadElement,
    html: HTMLHtmlElement, div: HTMLDivElement, span: HTMLSpanElement, p: HTMLParagraphElement, meta: HTMLMetaElement,
    label: HTMLLabelElement, ul: HTMLUListElement, ol: HTMLOListElement, li: HTMLLIElement, table: HTMLTableElement,
    tr: HTMLTableRowElement, td: HTMLTableCellElement, th: HTMLTableCellElement, h1: HTMLHeadingElement,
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
      else if (name === "style" || (name === "link" && /stylesheet/i.test(n.getAttribute("rel") || ""))) H.stylesChanged();
    };
    if (!children) check(node);
    if (node.nodeType === 1 || node.nodeType === 11) for (const id of H.descendantElements(node.__rc_id)) check(wrap(id));
  }
  function attrHook(el, name) {
    const tag = el.localName;
    if (tag === "link" && (name === "href" || name === "rel" || name === "media")) H.stylesChanged();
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
  class PerformanceObserver { constructor() {} observe() {} disconnect() {} takeRecords() { return []; } }
  PerformanceObserver.supportedEntryTypes = [];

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
    get compatMode() { return "CSS1Compat"; }
    get characterSet() { return "UTF-8"; } get charset() { return "UTF-8"; } get inputEncoding() { return "UTF-8"; }
    get contentType() { return "text/html"; }
    get defaultView() { return G; }
    get doctype() { return { name: "html", publicId: "", systemId: "" }; }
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
    get fullscreenElement() { return null; }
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
    createRange() { return { setStart() {}, setEnd() {}, selectNodeContents() {}, collapse() {}, getBoundingClientRect: () => new DOMRect(), getClientRects: () => [], createContextualFragment: (h) => { const t = this.createElement("template"); t.innerHTML = h; return t.content; } }; }
    createTreeWalker(root) { const all = [root, ...root.querySelectorAll("*")]; let i = 0; return { currentNode: root, nextNode() { i++; this.currentNode = all[i] || null; return this.currentNode; } }; }
    createNodeIterator(root) { return this.createTreeWalker(root); }
    importNode(n, deep) { return n.cloneNode(deep); }
    adoptNode(n) { return n; }
    elementFromPoint(x, y) { return wrap(H.elementAt(x, y)); }
    elementsFromPoint(x, y) { const e = this.elementFromPoint(x, y); return e ? [e] : []; }
    getSelection() { return G.getSelection(); }
    execCommand() { return false; }
    queryCommandSupported() { return false; }
    open() { return this; } close() {}
    write(...s) { H.documentWrite(s.join("")); }
    writeln(...s) { this.write(s.join("") + "\n"); }
    exitFullscreen() { return Promise.resolve(); }
    startViewTransition(cb) { const p = Promise.resolve().then(() => cb && cb()); return { finished: p, ready: p, updateCallbackDone: p, skipTransition() {} }; }
  }
  mixin(Document, parentMixin);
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
    get baseURI() { return G.document.baseURI; }
    get ownerDocument() { return null; }
    get implementation() { return IMPLEMENTATION; }
    get cookie() { return ""; } set cookie(v) {}
    getElementById(id) { const r = H.query(this.__rc_id, "#" + CSS.escape(String(id)), true); return r && r.length ? wrap(r[0]) : null; }
    createElement(t) { return G.document.createElement(t); }
    createElementNS(ns, t) { return G.document.createElementNS(ns, t); }
    createTextNode(s) { return G.document.createTextNode(s); }
    createComment(s) { return G.document.createComment(s); }
    createDocumentFragment() { return G.document.createDocumentFragment(); }
    createEvent(t) { return G.document.createEvent(t); }
    createRange() { return G.document.createRange(); }
    importNode(n, deep) { return n.cloneNode(deep); }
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
    createDocumentType(name) { return { name, publicId: "", systemId: "" }; },
    hasFeature() { return true; },
  };
  class DOMParser {
    parseFromString(str, type) {
      type = String(type || "text/html");
      if (type === "text/html") return inertDocument(str);
      // XML is parsed as HTML; good enough for simple SVG/XML snippets.
      return inertDocument(str);
    }
  }
  class XMLSerializer { serializeToString(n) { return n.outerHTML !== undefined ? n.outerHTML : n.textContent; } }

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
    try { if (typeof fn === "function") fn(...args); else (0, eval)(String(fn)); } catch (e) { reportError(e); }
  };
  H.hookFrame = function () {
    const cbs = [...RAF.values()]; RAF.clear();
    const now = H.now();
    for (const cb of cbs) { try { cb(now); } catch (e) { reportError(e); } }
  };
  H.hookFetchDone = function (id, status, url, ctype, body, error) {
    const p = FETCHES.get(id);
    if (!p) return;
    FETCHES.delete(id);
    p(status, url, ctype, body, error);
  };
  const USER_ACTIVATION = { has: false, at: -1e9 };
  H.hookDispatch = function (target, type, init) {
    if (type === "scroll" || type === "resize") ioSchedule(0);
    const t = target === -1 ? G : target === -2 ? (G.document.__rc_focus || G.document.body || G.document) : wrap(target);
    if (!t) return true;
    let ev;
    if (/^(click|dblclick|mouse|contextmenu|auxclick)/.test(type)) ev = new MouseEvent(type, init);
    else if (/^pointer/.test(type)) ev = new PointerEvent(type, init);
    else if (/^key/.test(type)) ev = new KeyboardEvent(type, init);
    else if (/^(focus|blur)/.test(type)) ev = new FocusEvent(type, init);
    else ev = new Event(type, init);
    ev.__rc_trusted = true;
    if (/^(click|mousedown|mouseup|pointerdown|pointerup|keydown|keyup|touchend)$/.test(type)) { USER_ACTIVATION.has = true; USER_ACTIVATION.at = performance.now(); }
    // navigation timing
    if (type === "DOMContentLoaded" && target === 0) {
      PERF_TIMES.domInteractive = PERF_TIMES.domContentLoadedEventStart = H.now();
      const r = t.dispatchEvent(ev);
      PERF_TIMES.domContentLoadedEventEnd = H.now();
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
  class Response {
    // __rc_body is a string (text responses) or a Uint8Array (binary ones).
    constructor(body, init) { init = init || {}; this.__rc_body = body == null ? "" : body instanceof ArrayBuffer || ArrayBuffer.isView(body) || body instanceof Blob ? toBytes(body).slice() : String(body); this.status = init.status === undefined ? 200 : init.status; this.statusText = init.statusText || ""; this.headers = new Headers(init.headers); this.url = init.url || ""; this.ok = this.status >= 200 && this.status < 300; this.redirected = false; this.type = "basic"; this.bodyUsed = false; }
    __rc_text() { return typeof this.__rc_body === "string" ? this.__rc_body : utf8Decode(this.__rc_body); }
    __rc_bytes() { return typeof this.__rc_body === "string" ? utf8Encode(this.__rc_body) : this.__rc_body; }
    text() { this.bodyUsed = true; return Promise.resolve(this.__rc_text()); }
    json() { this.bodyUsed = true; return Promise.resolve().then(() => JSON.parse(this.__rc_text())); }
    arrayBuffer() { this.bodyUsed = true; return Promise.resolve(this.__rc_bytes().slice().buffer); }
    bytes() { this.bodyUsed = true; return Promise.resolve(this.__rc_bytes().slice()); }
    blob() { this.bodyUsed = true; return Promise.resolve(new Blob([this.__rc_bytes()], { type: this.headers.get("content-type") || "" })); }
    get body() { const b = this.__rc_bytes(); let done = false; return { getReader: () => ({ read: () => Promise.resolve(done ? { done: true, value: undefined } : (done = true, { done: false, value: b })), releaseLock() {}, cancel: () => Promise.resolve() }), locked: false, cancel: () => Promise.resolve() }; }
    clone() { return new Response(this.__rc_body, { status: this.status, headers: this.headers, url: this.url }); }
    static json(d, i) { return new Response(JSON.stringify(d), Object.assign({ headers: { "content-type": "application/json" } }, i)); }
    static error() { return new Response("", { status: 0 }); }
  }
  function bodyText(b, headers) {
    if (b === undefined || b === null) return undefined;
    if (typeof b === "string") { if (!headers.has("content-type")) headers.set("content-type", "text/plain;charset=UTF-8"); return b; }
    if (b instanceof URLSearchParams) { if (!headers.has("content-type")) headers.set("content-type", "application/x-www-form-urlencoded;charset=UTF-8"); return b.toString(); }
    if (b instanceof FormData) { if (!headers.has("content-type")) headers.set("content-type", "application/x-www-form-urlencoded;charset=UTF-8"); return new URLSearchParams(b.__rc_l.map(([k, v]) => [k, typeof v === "string" ? v : ""])).toString(); }
    if (b instanceof Blob) { if (!headers.has("content-type") && b.type) headers.set("content-type", b.type); return b.__rc_b; }
    if (b instanceof ArrayBuffer || ArrayBuffer.isView(b)) return toBytes(b).slice();
    return String(b);
  }
  class Request {
    constructor(input, init) {
      init = init || {};
      const src = input instanceof Request ? input : null;
      this.url = src ? src.url : new URL(String(input), G.document.baseURI).href;
      this.method = (init.method || (src && src.method) || "GET").toUpperCase();
      this.headers = new Headers(init.headers || (src && src.headers));
      this.signal = init.signal || (src && src.signal) || null;
      this.credentials = init.credentials || "same-origin";
      this.mode = init.mode || "cors";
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
      const body = req.method === "GET" || req.method === "HEAD" || req.__rc_body === undefined ? undefined : Array.from(toBytes(req.__rc_body));
      const id = H.fetchStart(req.url, req.method, hdrs, body);
      if (id < 0) return reject(new TypeError("Failed to fetch"));
      if (req.signal) req.signal.addEventListener("abort", () => { if (FETCHES.delete(id)) reject(req.signal.reason); });
      FETCHES.set(id, (status, url, ctype, body, error) => {
        if (error) reject(new TypeError("Failed to fetch: " + error));
        else resolve(new Response(body, { status, url, headers: { "content-type": ctype } }));
      });
    });
  }
  class XMLHttpRequest extends EventTarget {
    constructor() { super(); this.readyState = 0; this.status = 0; this.statusText = ""; this.responseText = ""; this.response = ""; this.responseType = ""; this.responseURL = ""; this.timeout = 0; this.withCredentials = false; this.__rc_h = {}; this.upload = new EventTarget(); }
    open(method, url) { this.__rc_m = String(method).toUpperCase(); this.__rc_u = new URL(url, G.document.baseURI).href; this.readyState = 1; this.__rc_fire("readystatechange"); }
    setRequestHeader(k, v) { this.__rc_h[k] = v; }
    getResponseHeader(k) { return String(k).toLowerCase() === "content-type" ? this.__rc_ct || null : null; }
    getAllResponseHeaders() { return this.__rc_ct ? "content-type: " + this.__rc_ct + "\r\n" : ""; }
    overrideMimeType() {}
    abort() { this.__rc_aborted = true; }
    __rc_fire(t) { this.dispatchEvent(new ProgressEvent(t)); }
    send(body) {
      fetch(this.__rc_u, { method: this.__rc_m, headers: this.__rc_h, body: this.__rc_m === "GET" || this.__rc_m === "HEAD" ? undefined : body }).then(r => Promise.resolve().then(() => {
        if (this.__rc_aborted) return;
        this.status = r.status; this.responseURL = r.url; this.__rc_ct = r.headers.get("content-type");
        const rt = this.responseType;
        if (rt === "arraybuffer") this.response = r.__rc_bytes().slice().buffer;
        else if (rt === "blob") this.response = new Blob([r.__rc_bytes()], { type: this.__rc_ct || "" });
        else {
          const t = r.__rc_text();
          this.responseText = t;
          this.response = rt === "json" ? (() => { try { return JSON.parse(t); } catch (e) { return null; } })() : t;
        }
        this.readyState = 4; this.__rc_fire("readystatechange"); this.__rc_fire("load"); this.__rc_fire("loadend");
      }), e => { if (this.__rc_aborted) return; this.readyState = 4; this.__rc_fire("readystatechange"); this.__rc_fire("error"); this.__rc_fire("loadend"); });
    }
  }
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
    __rc_set(p) { [this.__rc_href, this.protocol, this.username, this.password, this.hostname, this.port, this.pathname, this.__rc_search, this.__rc_hash, this.origin] = p; if (this.__rc_sp) { this.__rc_sp.__rc_l = new URLSearchParams(this.__rc_search).__rc_l; } }
    __rc_sync() { const q = this.__rc_sp.toString(); this.search = q ? "?" + q : ""; }
    __rc_rebuild() { const auth = this.username ? this.username + (this.password ? ":" + this.password : "") + "@" : ""; const host = this.hostname + (this.port ? ":" + this.port : ""); const special = /^(https?|ftp|wss?|file):$/.test(this.protocol); const s = this.protocol + (special || host ? "//" + auth + host : "") + this.pathname + this.__rc_search + this.__rc_hash; const p = H.urlParse(s, null); if (p) this.__rc_set(p); }
    get href() { return this.__rc_href; } set href(v) { const p = H.urlParse(String(v), null); if (!p) throw new TypeError("Invalid URL"); this.__rc_set(p); }
    get host() { return this.hostname + (this.port ? ":" + this.port : ""); }
    set host(v) { const [h, p] = String(v).split(":"); this.hostname = h; this.port = p || ""; this.__rc_rebuild(); }
    get search() { return this.__rc_search; } set search(v) { v = String(v); this.__rc_search = v && v !== "?" ? (v[0] === "?" ? v : "?" + v) : ""; this.__rc_rebuild(); }
    get hash() { return this.__rc_hash; } set hash(v) { v = String(v); this.__rc_hash = v && v !== "#" ? (v[0] === "#" ? v : "#" + v) : ""; this.__rc_rebuild(); }
    get searchParams() { if (!this.__rc_sp) { this.__rc_sp = new URLSearchParams(this.__rc_search); this.__rc_sp.__rc_u = this; } return this.__rc_sp; }
    toString() { return this.__rc_href; } toJSON() { return this.__rc_href; }
    static canParse(u, b) { return !!H.urlParse(String(u), b === undefined ? null : String(b)); }
    static parse(u, b) { try { return new URL(u, b); } catch (e) { return null; } }
    static createObjectURL(b) { const u = "blob:" + (location.origin === "null" ? "null" : location.origin) + "/" + crypto.randomUUID(); BLOB_URLS.set(u, b); return u; }
    static revokeObjectURL(u) { BLOB_URLS.delete(String(u)); }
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
    get _s() { return utf8Decode(this.__rc_b); }
    text() { return Promise.resolve(utf8Decode(this.__rc_b)); }
    arrayBuffer() { return Promise.resolve(this.__rc_b.slice().buffer); }
    bytes() { return Promise.resolve(this.__rc_b.slice()); }
    slice(a, b, type) { const x = new Blob([], { type: type || "" }); x.__rc_b = this.__rc_b.slice(a, b); return x; }
    stream() { const b = this.__rc_b; return { getReader() { let done = false; return { read() { if (done) return Promise.resolve({ done: true, value: undefined }); done = true; return Promise.resolve({ done: false, value: b }); }, releaseLock() {}, cancel() { return Promise.resolve(); } }; } }; }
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
    else if (v instanceof Blob) out = v;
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
  class File extends Blob { constructor(p, n, o) { super(p, o); this.name = n; this.lastModified = Date.now(); } }
  class FormData { constructor() { this.__rc_l = []; } append(k, v) { this.__rc_l.push([k, v]); } get(k) { const e = this.__rc_l.find(x => x[0] === k); return e ? e[1] : null; } getAll(k) { return this.__rc_l.filter(x => x[0] === k).map(x => x[1]); } has(k) { return this.__rc_l.some(x => x[0] === k); } set(k, v) { this.delete(k); this.append(k, v); } delete(k) { this.__rc_l = this.__rc_l.filter(x => x[0] !== k); } entries() { return this.__rc_l[Symbol.iterator](); } [Symbol.iterator]() { return this.entries(); } forEach(f) { this.__rc_l.forEach(([k, v]) => f(v, k, this)); } }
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
  // [oscpu, screen w, screen h, cores, memory, languages, privacy level]
  const FP = H.fingerprint();
  const FP_LANGS = Object.freeze(FP[5].split(","));
  const navigator = {
    userAgent: H.userAgent(), appName: "Netscape", appVersion: "5.0 (" + FP[0].split(";")[0] + ")", appCodeName: "Mozilla", product: "Gecko", productSub: "20100101", vendor: "", vendorSub: "",
    platform: H.platform(), oscpu: FP[0], language: FP_LANGS[0], languages: FP_LANGS, onLine: true, cookieEnabled: true, doNotTrack: "1",
    hardwareConcurrency: +FP[3], maxTouchPoints: H.touch() ? 5 : 0, webdriver: false, pdfViewerEnabled: false, deviceMemory: +FP[4],
    globalPrivacyControl: true,
    plugins: [], mimeTypes: [],
    connection: { effectiveType: "4g", downlink: 10, rtt: 50, saveData: false, addEventListener() {} },
    clipboard: { writeText: () => Promise.reject(new DOMException("denied", "NotAllowedError")), readText: () => Promise.reject(new DOMException("denied", "NotAllowedError")) },
    permissions: { query: () => Promise.resolve({ state: "denied", addEventListener() {} }) },
    mediaDevices: { enumerateDevices: () => Promise.resolve([]), getUserMedia: () => Promise.reject(new DOMException("denied", "NotAllowedError")) },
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
      try { abs = new URL(String(url), G.document.baseURI); } catch (e) { throw new TypeError("sendBeacon: invalid URL"); }
      if (abs.protocol !== "http:" && abs.protocol !== "https:") throw new TypeError("sendBeacon: URL must be http(s)");
      const headers = new Headers();
      const body = bodyText(data === undefined ? null : data, headers);
      const hdrs = []; headers.forEach((v, k) => hdrs.push([k, v]));
      const id = H.fetchStart(abs.href, "POST", hdrs, body === undefined ? undefined : Array.from(toBytes(body)));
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
      return m;
    }
    measure(name, start, end) {
      if (arguments.length < 1) throw new TypeError("Performance.measure: At least 1 argument required, but only 0 passed");
      const at = v => {
        if (v === undefined) return undefined;
        if (typeof v === "number") return v;
        const m = perfFind(String(v), "mark").pop();
        if (!m) {
          if (v in PERF_TIMES) return PERF_TIMES[v];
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
  function matchMedia(q) {
    const mql = new EventTarget();
    Object.defineProperty(mql, "matches", { get: () => H.mediaMatches(String(q)) });
    mql.media = String(q); mql.onchange = null;
    mql.addListener = cb => mql.addEventListener("change", cb);
    mql.removeListener = cb => mql.removeEventListener("change", cb);
    return mql;
  }
  function getComputedStyle(el, pseudo) {
    const id = idOf(el);
    return new Proxy({}, {
      get(_, k) {
        if (k === "getPropertyValue") return p => H.computed(id, String(p));
        if (k === "getPropertyPriority") return () => "";
        if (k === "length") return 0;
        if (typeof k !== "string") return undefined;
        return H.computed(id, k.startsWith("--") ? k : camelToKebab(k));
      },
    });
  }
  const crypto = {
    getRandomValues(a) {
      if (!ArrayBuffer.isView(a) || a instanceof Float32Array || a instanceof Float64Array) throw new DOMException("not an integer array", "TypeMismatchError");
      if (a.byteLength > 65536) throw new DOMException("too many bytes requested", "QuotaExceededError");
      const b = H.randomBytes(a.byteLength); new Uint8Array(a.buffer, a.byteOffset, a.byteLength).set(b); return a;
    },
    randomUUID() { const h = [...crypto.getRandomValues(new Uint8Array(16))].map(b => b.toString(16).padStart(2, "0")); h[6] = "4" + h[6][1]; h[8] = ((parseInt(h[8], 16) & 0x3f) | 0x80).toString(16); return h.slice(0, 4).join("") + "-" + h.slice(4, 6).join("") + "-" + h.slice(6, 8).join("") + "-" + h.slice(8, 10).join("") + "-" + h.slice(10).join(""); },
    subtle: {
      digest(alg, data) {
        const name = String(typeof alg === "object" && alg ? alg.name : alg).toUpperCase().replace(/^SHA(\d)/, "SHA-$1");
        try {
          const out = H.digest(name, Array.from(toBytes(data)));
          if (!out) return Promise.reject(new DOMException("Unsupported algorithm " + name, "NotSupportedError"));
          return Promise.resolve(new Uint8Array(out).buffer);
        } catch (e) { return Promise.reject(e); }
      },
    },
  };
  const consoleImpl = {};
  for (const [name, level] of [["log", 0], ["info", 0], ["debug", 0], ["trace", 0], ["warn", 1], ["error", 2], ["assert", 2], ["table", 0], ["dir", 0], ["group", 0], ["groupCollapsed", 0], ["groupEnd", 0], ["time", 0], ["timeEnd", 0], ["timeLog", 0], ["count", 0], ["countReset", 0], ["clear", 0]]) {
    consoleImpl[name] = function (...a) {
      if (name === "assert") { if (a[0]) return; a = a.slice(1); }
      H.log(level, a.map(x => { try { return typeof x === "string" ? x : x instanceof Error ? String(x) : JSON.stringify(x); } catch (e) { return String(x); } }).join(" "));
    };
  }
  class Audio extends HTMLAudioElement { constructor(src) { const a = G.document.createElement("audio"); a.preload = "auto"; if (src !== undefined) a.src = src; return a; } }
  class Image extends HTMLImageElement { constructor(w, h) { const i = G.document.createElement("img"); if (w) i.width = w; if (h) i.height = h; return i; } }
  class Option extends HTMLOptionElement { constructor(t, v) { const o = G.document.createElement("option"); if (t) o.textContent = t; if (v !== undefined) o.value = v; return o; } }
  class Worker extends EventTarget { constructor() { super(); throw new DOMException("Workers are not supported yet", "NotSupportedError"); } }
  class BroadcastChannel extends EventTarget { constructor(n) { super(); this.name = n; } postMessage() {} close() {} }
  class MessageChannel { constructor() { this.port1 = new MessagePort(); this.port2 = new MessagePort(); this.port1.__rc_other = this.port2; this.port2.__rc_other = this.port1; } }
  class MessagePort extends EventTarget { postMessage(d) { const o = this.__rc_other; if (o) setTimeout(() => { const e = new MessageEvent("message", { data: d }); o.dispatchEvent(e); if (typeof o.onmessage === "function") {} }, 0); } start() {} close() {} }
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
        for (const a of observed) { const v = H.getAttr(id, a); if (v !== null) ceCall(el, "attributeChangedCallback", a, null, v); }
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
    upgrade(root) { if (root && root.querySelectorAll) for (const el of root.querySelectorAll("*")) void el; },
  };
  function getSelection() { return { rangeCount: 0, isCollapsed: true, type: "None", toString: () => "", removeAllRanges() {}, addRange() {}, getRangeAt() { return null; }, collapse() {}, empty() {} }; }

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
    "IDBFactory", "IDBDatabase", "IDBRequest", "IDBKeyRange", "Notification", "PerformanceEntry", "PerformanceNavigationTiming",
    "PerformanceResourceTiming", "PerformanceMark", "PerformanceMeasure", "PerformanceLongTaskTiming", "PerformancePaintTiming",
    "RTCPeerConnection", "ReadableStream", "WritableStream", "TransformStream", "CompressionStream",
    "DecompressionStream", "CanvasRenderingContext2D", "WebGLRenderingContext", "WebGL2RenderingContext", "ImageData", "ImageBitmap",
    "OffscreenCanvas", "Path2D", "DOMMatrix", "DOMMatrixReadOnly", "DOMPoint", "DOMPointReadOnly", "DOMQuad", "ElementInternals",
    "CustomElementRegistry", "ShadowRoot", "HTMLFieldSetElement", "HTMLLegendElement", "HTMLDataListElement", "HTMLOutputElement",
    "HTMLProgressElement", "HTMLMeterElement", "HTMLMapElement", "HTMLAreaElement", "HTMLTableSectionElement", "HTMLTableCaptionElement",
    "HTMLTableColElement", "HTMLQuoteElement", "HTMLModElement", "HTMLMenuElement", "HTMLBaseElement", "HTMLFrameSetElement",
    "HTMLFrameElement", "HTMLMarqueeElement", "HTMLParamElement", "HTMLTrackElement", "HTMLDListElement", "HTMLDataElement",
    "SVGGraphicsElement", "SVGPathElement", "SVGGElement", "SVGUseElement", "SVGSymbolElement", "SVGImageElement", "SVGTextElement",
    "SVGAnimatedString", "SVGRectElement", "SVGCircleElement", "MathMLElement", "FileReader", "FileList", "Clipboard", "ClipboardItem",
    "DataTransfer", "Gamepad", "Geolocation", "PushManager", "ServiceWorkerContainer", "Cache", "CacheStorage", "Lock", "LockManager",
    "Permissions", "PermissionStatus", "VisualViewport", "BarProp", "External", "Plugin", "PluginArray", "MimeType", "MimeTypeArray",
    "TextTrack", "VideoTrack", "AudioTrack", "AudioContext", "OfflineAudioContext", "AnimationEffect",
    "KeyframeEffect", "Animation", "AnimationTimeline", "DocumentTimeline", "ScrollTimeline", "Highlight", "Sanitizer", "TrustedHTML",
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
    "SpeechSynthesisVoice", "AnalyserNode", "AudioBuffer", "AudioBufferSourceNode", "AudioDestinationNode", "AudioListener", "AudioNode",
    "AudioParam", "AudioParamMap", "AudioProcessingEvent", "AudioScheduledSourceNode", "AudioWorklet", "AudioWorkletNode",
    "BaseAudioContext", "BiquadFilterNode", "ChannelMergerNode", "ChannelSplitterNode", "ConstantSourceNode", "ConvolverNode",
    "DelayNode", "DynamicsCompressorNode", "GainNode", "IIRFilterNode", "MediaElementAudioSourceNode", "MediaStreamAudioDestinationNode",
    "MediaStreamAudioSourceNode", "OfflineAudioCompletionEvent", "OscillatorNode", "PannerNode", "PeriodicWave", "ScriptProcessorNode",
    "StereoPannerNode", "WaveShaperNode", "CSSAnimation", "CSSConditionRule", "CSSContainerRule", "CSSCounterStyleRule",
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
  extraInterfaces.ShadowRoot = DocumentFragment;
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
  Object.defineProperty(G, "length", { get() { return G.document.getElementsByTagName("iframe").length; }, set(v) {}, configurable: true, enumerable: true });
  const globals = {
    Window, Location, History, Navigator, Screen, Performance, Crypto,
    window: G, self: G, globalThis: G, frames: G, parent: G, top: G, opener: null, frameElement: null,
    document, location, history, navigator, screen, performance, crypto, CSS, console: consoleImpl,
    localStorage: storageProxy("local"), sessionStorage: storageProxy("session"),
    customElements, visualViewport: null, name: "", closed: false, status: "", origin: "",
    ...EVENTS,
    EventTarget, Node, Element, HTMLElement, SVGElement, SVGSVGElement: SVGElement, Text, Comment, CharacterData, DocumentFragment, Document, HTMLDocument: Document, ShadowRoot: DocumentFragment, Attr, NamedNodeMap, NodeList, HTMLCollection: NodeList, DOMTokenList,
    CSSStyleDeclaration, CSSStyleSheet, DOMRect, DOMRectReadOnly: DOMRect, DOMException,
    HTMLAnchorElement, HTMLImageElement, HTMLScriptElement, HTMLLinkElement, HTMLStyleElement, HTMLTemplateElement, HTMLInputElement,
    HTMLTextAreaElement, HTMLButtonElement, HTMLSelectElement, HTMLOptionElement, HTMLFormElement, HTMLIFrameElement, HTMLCanvasElement,
    HTMLMediaElement, HTMLVideoElement, HTMLAudioElement, HTMLDialogElement, HTMLDetailsElement, HTMLBodyElement, HTMLHeadElement,
    HTMLHtmlElement, HTMLDivElement, HTMLSpanElement, HTMLParagraphElement, HTMLMetaElement, HTMLLabelElement, HTMLUListElement,
    HTMLOListElement, HTMLLIElement, HTMLTableElement, HTMLTableRowElement, HTMLTableCellElement, HTMLHeadingElement, HTMLPreElement,
    HTMLBRElement, HTMLHRElement, HTMLUnknownElement, HTMLSlotElement, HTMLTimeElement, HTMLPictureElement, HTMLSourceElement, HTMLObjectElement, HTMLEmbedElement, HTMLTitleElement,
    Image, Option, Audio,
    MutationObserver, IntersectionObserver, IntersectionObserverEntry, ResizeObserver, PerformanceObserver,
    setTimeout, setInterval, clearTimeout, clearInterval: clearTimeout, requestAnimationFrame, cancelAnimationFrame,
    requestIdleCallback, cancelIdleCallback, IdleDeadline, queueMicrotask,
    fetch, Headers, Request, Response, XMLHttpRequest, AbortController, AbortSignal, FormData, Blob, File,
    URL, URLSearchParams, TextEncoder, TextDecoder, btoa, atob, Storage,
    DOMParser, XMLSerializer, DOMImplementation: Object,
    matchMedia, getComputedStyle, getSelection, Worker, SharedWorker: Worker, BroadcastChannel, MessageChannel, MessagePort,
    structuredClone: v => structuredClone(v), FileReader,
    reportError, alert() {}, confirm() { return false; }, prompt() { return null; }, print() {}, open() { return null; }, close() {}, stop() {}, focus() {}, blur() {},
    postMessage(data) { setTimeout(() => G.dispatchEvent(new MessageEvent("message", { data, origin: location.origin, source: G })), 0); },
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
  Object.defineProperty(G, "crossOriginIsolated", { get: () => false, configurable: true, enumerable: true });
  Object.defineProperty(G, "isSecureContext", { get: () => /^https:|^about:|^file:|^wss:|^https?:\/\/(localhost|127\.0\.0\.1|\[::1\])(:|\/|$)/.test(H.url()), configurable: true, enumerable: true });
  for (const k of ["MediaSource", "SourceBuffer", "SourceBufferList", "TimeRanges", "MediaError"]) {
    Object.defineProperty(G, k, {
      get() { return loadMedia()[k]; },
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

  // Firefox's shapes for the window's own properties that are not plain
  // non-enumerable values (getter/Setter, enumerable, configurable, writable).
  const WINDOW_SHAPES = "undefined:V,NaN:V,Infinity:V,close:Vecw,stop:Vecw,focus:Vecw,blur:Vecw,open:Vecw,alert:Vecw,confirm:Vecw,prompt:Vecw,print:Vecw,postMessage:Vecw,captureEvents:Vecw,releaseEvents:Vecw,getSelection:Vecw,getComputedStyle:Vecw,matchMedia:Vecw,moveTo:Vecw,moveBy:Vecw,resizeTo:Vecw,resizeBy:Vecw,scroll:Vecw,scrollTo:Vecw,scrollBy:Vecw,getDefaultComputedStyle:Vecw,scrollByLines:Vecw,scrollByPages:Vecw,updateCommands:Vecw,find:Vecw,dump:Vecw,setResizable:Vecw,requestIdleCallback:Vecw,cancelIdleCallback:Vecw,requestAnimationFrame:Vecw,cancelAnimationFrame:Vecw,reportError:Vecw,btoa:Vecw,atob:Vecw,setTimeout:Vecw,clearTimeout:Vecw,setInterval:Vecw,clearInterval:Vecw,queueMicrotask:Vecw,createImageBitmap:Vecw,structuredClone:Vecw,fetch:Vecw,self:GSec,name:GSec,history:Gec,navigation:GSec,customElements:Gec,locationbar:GSec,menubar:GSec,personalbar:GSec,scrollbars:GSec,statusbar:GSec,toolbar:GSec,status:GSec,closed:Gec,event:GSec,frames:GSec,length:GSec,opener:GSec,parent:GSec,frameElement:Gec,navigator:Gec,clientInformation:GSec,external:GSec,screen:GSec,innerWidth:GSec,innerHeight:GSec,scrollX:GSec,pageXOffset:GSec,scrollY:GSec,pageYOffset:GSec,screenLeft:GSec,screenTop:GSec,screenX:GSec,screenY:GSec,outerWidth:GSec,outerHeight:GSec,performance:GSec,mozInnerScreenX:Gec,mozInnerScreenY:Gec,devicePixelRatio:GSec,scrollMaxX:GSec,scrollMaxY:GSec,fullScreen:GSec,ondevicemotion:GSec,ondeviceorientation:GSec,ondeviceorientationabsolute:GSec,InstallTrigger:GSec,visualViewport:GSec,cookieStore:Gec,originAgentCluster:Gec,documentPictureInPicture:Gec,crypto:Gec,onabort:GSec,onblur:GSec,onfocus:GSec,oncancel:GSec,onauxclick:GSec,onbeforeinput:GSec,onbeforematch:GSec,onbeforetoggle:GSec,oncanplay:GSec,oncanplaythrough:GSec,onchange:GSec,onclick:GSec,onclose:GSec,oncontentvisibilityautostatechange:GSec,oncontextlost:GSec,oncontextmenu:GSec,oncommand:GSec,oncontextrestored:GSec,oncopy:GSec,oncuechange:GSec,oncut:GSec,ondblclick:GSec,ondrag:GSec,ondragend:GSec,ondragenter:GSec,ondragexit:GSec,ondragleave:GSec,ondragover:GSec,ondragstart:GSec,ondrop:GSec,ondurationchange:GSec,onemptied:GSec,onended:GSec,onformdata:GSec,oninput:GSec,oninvalid:GSec,onkeydown:GSec,onkeypress:GSec,onkeyup:GSec,onload:GSec,onloadeddata:GSec,onloadedmetadata:GSec,onloadstart:GSec,onmousedown:GSec,onmouseenter:GSec,onmouseleave:GSec,onmousemove:GSec,onmouseout:GSec,onmouseover:GSec,onmouseup:GSec,onwheel:GSec,onpaste:GSec,onpause:GSec,onplay:GSec,onplaying:GSec,onprogress:GSec,onratechange:GSec,onreset:GSec,onresize:GSec,onscroll:GSec,onscrollend:GSec,onsecuritypolicyviolation:GSec,onseeked:GSec,onseeking:GSec,onselect:GSec,onslotchange:GSec,onstalled:GSec,onsubmit:GSec,onsuspend:GSec,ontimeupdate:GSec,onvolumechange:GSec,onwaiting:GSec,onselectstart:GSec,onselectionchange:GSec,ontoggle:GSec,onpointercancel:GSec,onpointerdown:GSec,onpointerup:GSec,onpointermove:GSec,onpointerout:GSec,onpointerover:GSec,onpointerenter:GSec,onpointerleave:GSec,onpointerrawupdate:GSec,ongotpointercapture:GSec,onlostpointercapture:GSec,onmozfullscreenchange:GSec,onmozfullscreenerror:GSec,onanimationcancel:GSec,onanimationend:GSec,onanimationiteration:GSec,onanimationstart:GSec,ontransitioncancel:GSec,ontransitionend:GSec,ontransitionrun:GSec,ontransitionstart:GSec,onwebkitanimationend:GSec,onwebkitanimationiteration:GSec,onwebkitanimationstart:GSec,onwebkittransitionend:GSec,onerror:GSec,pushManager:Gec,speechSynthesis:Gec,onafterprint:GSec,onbeforeprint:GSec,onbeforeunload:GSec,onhashchange:GSec,onlanguagechange:GSec,onmessage:GSec,onmessageerror:GSec,onoffline:GSec,ononline:GSec,onpagehide:GSec,onpagereveal:GSec,onpageshow:GSec,onpageswap:GSec,onpopstate:GSec,onrejectionhandled:GSec,onstorage:GSec,onunhandledrejection:GSec,onunload:GSec,ongamepadconnected:GSec,ongamepaddisconnected:GSec,localStorage:Gec,origin:GSec,crossOriginIsolated:Gec,isSecureContext:Gec,indexedDB:Gec,caches:Gec,scheduler:GSec,trustedTypes:Gec,sessionStorage:Gec,window:Ge,document:Ge,location:GSe,top:Ge";
  // Window members only Firefox has, made when the globals are sealed.
  const WINDOW_EXTRA = {
    captureEvents: [0, () => {}], releaseEvents: [0, () => {}], moveBy: [2, () => {}], resizeBy: [2, () => {}],
    getDefaultComputedStyle: [1, (el, p) => G.getComputedStyle(el, p)], scrollByLines: [1, n => G.scrollBy(0, 19 * (Number(n) || 0))],
    scrollByPages: [1, n => G.scrollBy(0, G.innerHeight * (Number(n) || 0))], updateCommands: [1, () => {}], find: [0, () => false],
    dump: [1, () => {}], setResizable: [1, () => {}],
    createImageBitmap: [1, () => Promise.reject(new DOMException("The object is in an invalid state.", "InvalidStateError"))],
  };
  const WINDOW_ATTRS = {
    event: () => CURRENT_EVENT, clientInformation: () => G.navigator, external: () => EXTERNAL,
    mozInnerScreenX: () => G.screenX || 0, mozInnerScreenY: () => G.screenY || 0,
    scrollMaxX: () => Math.max(0, (G.document.documentElement ? G.document.documentElement.scrollWidth : 0) - G.innerWidth),
    scrollMaxY: () => Math.max(0, (G.document.documentElement ? G.document.documentElement.scrollHeight : 0) - G.innerHeight),
    fullScreen: () => false, originAgentCluster: () => false, trustedTypes: () => TRUSTED_TYPES,
  };
  const EXTERNAL = { AddSearchProvider() {}, IsSearchProviderInstalled() { return 0; } };
  function shapeWindow() {
    const named = (f, n) => { Object.defineProperty(f, "name", { value: n, configurable: true }); return f; };
    for (const ent of WINDOW_SHAPES.split(",")) {
      const i = ent.lastIndexOf(":"), k = ent.slice(0, i), shape = ent.slice(i + 1);
      const getter = shape[0] === "G", setter = shape.includes("S"), en = shape.includes("e"), conf = shape.includes("c"), wr = shape.includes("w");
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
  H.hookSealNatives = function () {
    delete H.hookSealNatives;
    // Globals Firefox does not expose (SharedArrayBuffer only exists in
    // cross-origin isolated pages there) and newer engine proposals.
    for (const n of ["AudioTrack", "AudioTrackList", "VideoTrack", "VideoTrackList", "External", "MutationEvent",
      "PerformanceLongTaskTiming", "Report", "TouchEvent", "SharedArrayBuffer"]) delete G[n];
    for (const k of ["immutable", "sliceToImmutable", "transferToImmutable"]) delete ArrayBuffer.prototype[k];
    defineWebIdlConstants();
    shapeWindow();
    PLATFORM_GLOBALS = Reflect.ownKeys(G).filter(k => typeof k === "string" && !k.startsWith("__rc"));
    markNatives(G);
    for (const n of ["document", "navigator", "location", "history", "screen", "performance", "localStorage", "sessionStorage",
      "crypto", "console", "CSS", "customElements", "visualViewport", "Intl", "caches", "speechSynthesis", "trustedTypes"]) {
      let o; try { o = G[n]; } catch (e) { continue; }
      markNatives(o);
    }
    try { Object.defineProperty(G, Symbol.toStringTag, { value: "Window", configurable: true, writable: false, enumerable: false }); } catch (e) {}
  };
})();
