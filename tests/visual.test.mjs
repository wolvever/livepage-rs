import {test} from 'node:test';
import assert from 'node:assert/strict';
import {select} from '../scripts/selection.mjs';

const edit=(path,source,tag,field,value)=>{
  const {target}=select({path,source,query:{tag,base:4}});
  return select({path,source,query:{target,field,value,base:4}}).updated;
};
test('visual edits cover media, style, links, copy and removal across web languages',()=>{
  for(const [path,open,close] of [['index.html','',''],['App.vue','<template>','</template>'],['App.tsx','export default () => ','']]){
    let source=open+'<main><img src="old"/><video/><a>A</a><iframe/><i>one</i><b>B</b></main>'+close;
    const set=(tag,key,value)=>source=edit(path,source,tag,key,value);
    assert.match(set('img','image','/pic.png'),/src="\/pic.png"/);
    assert.match(set('video','video',{src:'/clip.mp4',poster:'/still.jpg'}),/poster="\/still.jpg"/);
    assert.match(source,/src="\/clip.mp4"/);
    assert.match(set('iframe','map','https://example.com/map'),/src="https:\/\/example.com\/map"/);
    assert.match(set('a','link','/about'),/href="\/about"/);
    assert.match(set('a','style','font-bold'),/class(Name)?="font-bold"/);
    assert.match(set('i','copy'),/<i>one<\/i><i>one<\/i>/);
    assert.doesNotMatch(set('b','delete'),/<b>/);
    assert.throws(()=>set('a','link','java\nscript:alert(1)'),/URL/);
    assert.throws(()=>set('video','video',{src:'/ok',poster:'data:test'}),/URL/);
  }
});
test('icon and map edits protect runtime expressions',()=>{
  const react=(src,tag,field,value)=>edit('App.tsx','const el = <main>'+src+'</main>',tag,field,value);
  assert.match(react('<Camera size={22}/>','Camera','icon','/star.svg'),/<img .*src="\/star.svg"/);
  assert.match(react('<Map option={{color:"blue", zoom:3}}/>','Map','map',{lat:0,lng:0,address:'Home'}),/color.*blue.*"lat":0/);
  assert.throws(()=>react('<Map option={settings}/>','Map','map',{lat:1,lng:2,address:'Home'}),/Dynamic/);
  assert.throws(()=>react('<img src={url}/>','img','image','x'),/Dynamic/);
  assert.throws(()=>react('<iframe/>','iframe','map','javascript:alert(1)'),/URL/);
  assert.throws(()=>react('<i id="unique"/>','i','copy'),/id/);
});

test('JSX in JS and static Vue bindings keep a literal edit target',()=>{
  assert.match(edit('Hero.js','const App=()=> <a href="/">Go</a>','a','class','brand'),/className="brand"/);
  assert.equal(edit('Hero.vue',`<template><a :href="'/about'">Go</a></template>`,'a','link','/docs'),
    '<template><a href="/docs">Go</a></template>');
  assert.throws(()=>edit('Hero.vue','<template><a :href="url">Go</a></template>','a','link','/docs'),/Dynamic/);
});
