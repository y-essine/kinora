// Ignore native build output: a native build writes thousands of files under ios/, and Metro
// watching them stalls Fast Refresh ("Refreshing..." forever) while xcbuild runs.
const { getDefaultConfig } = require('expo/metro-config');

const config = getDefaultConfig(__dirname);
const ignore = [/\/ios\/(build|Pods)\/.*/];
const prev = config.resolver.blockList;
config.resolver.blockList = prev ? [].concat(prev, ignore) : ignore;

module.exports = config;
