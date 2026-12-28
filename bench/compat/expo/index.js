import {registerRootComponent} from 'expo';
import {NativeModules,Text,View,Platform} from 'react-native';
import {WebView} from 'react-native-webview';
import React from 'react';
const base=NativeModules.SourceCode.scriptURL.split('/').slice(0,3).join('/');
function Check(){
  const [result,set]=React.useState('Waiting for the page');
  React.useEffect(()=>{fetch(base+'/fixture/ready?device='+Platform.OS).catch(()=>set('Cannot reach the server'))},[]);
  return <View style={{flex:1,paddingTop:64}}>
    <Text style={{padding:16,fontSize:18}}>LivePage · {result}</Text>
    <WebView source={{uri:base+'/fixture/index.html'}} onMessage={e=>set(e.nativeEvent.data)} injectedJavaScript={`
      const sample=setInterval(()=>{
        const b=document.querySelector('[data-run]:enabled');
        if(!b)return;
        clearInterval(sample);
        window.ReactNativeWebView.postMessage('Tap Drink twice and log glasses');
        const out=document.querySelector('output');
        new MutationObserver(()=>window.ReactNativeWebView.postMessage(out.textContent)).observe(out,{childList:true,subtree:true,characterData:true});
      },50);true;
    `}/>
  </View>
}
registerRootComponent(Check);
