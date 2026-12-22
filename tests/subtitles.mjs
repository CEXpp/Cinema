import assert from 'node:assert/strict'
import {decodeText,toVtt} from '../web/src/subtitles.ts'
assert.equal(decodeText(Uint8Array.from([0xd6,0xd0,0xce,0xc4]).buffer),'中文')
assert.equal(decodeText(Uint8Array.from([255,254,65,0]).buffer),'A')
assert.match(toVtt('1\r\n00:00:01,100 --> 00:00:04,000\r\n你好',-2),/00:00:00.000 --> 00:00:02.000/)
assert.match(toVtt('WEBVTT\n\n00:59.500 --> 01:02.000 align:start\nhello',.5),/00:01:00.000 --> 00:01:02.500 align:start/)
const ass=String.raw`[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:02.30,0:00:06.40,Default,,0,0,0,,{\i1}中文,第一行\N第二行 <ok>
Dialogue: 0,0:00:02.30,0:00:06.40,Default,,0,0,0,,{\p1}m 0 5 20`
assert.equal(toVtt(ass),'WEBVTT\n\n00:00:02.300 --> 00:00:06.400\n中文,第一行\n第二行 &lt;ok&gt;')
assert.throws(()=>toVtt('empty'))
assert.throws(()=>toVtt('00:00:01,000 --> 00:00:02,000\nhi',NaN))
console.log('Subtitle formats, encodings and timing checks passed')
