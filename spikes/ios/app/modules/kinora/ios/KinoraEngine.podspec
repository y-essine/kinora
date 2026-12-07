# The DJ engine: the Rust core (spikes/ios/core) and libmpv with its own FFmpeg, built by
# spikes/ios/scripts/build-ffmpeg.sh and build-core.sh into $KINORA_IOS_DEPS/lib
# (default ~/.local/share/kinora-ios/lib).
libs = ENV['KINORA_IOS_LIBS'] || File.join(ENV['KINORA_IOS_DEPS'] || File.join(Dir.home, '.local/share/kinora-ios'), 'lib')
link = %w[
  kinora_ios_core mpv avfilter avformat avcodec swresample swscale avdevice avutil
  ass freetype fribidi harfbuzz unibreak placebo lcms2 shaderc_combined moltenVK dovi uchardet bluray
  ssl crypto dav1d c++ z bz2 iconv xml2 expat resolv
].map { |l| "-l#{l}" }.join(' ')

Pod::Spec.new do |s|
  s.name           = 'KinoraEngine'
  s.version        = '0.1.0'
  s.summary        = "Kinora's DJ engine for the app"
  s.description    = s.summary
  s.license        = 'GPL-3.0-or-later'
  s.author         = 'Kinora'
  s.homepage       = 'https://github.com/y-essine/kinora'
  s.platforms      = { :ios => '16.4' }
  s.swift_version  = '5.9'
  s.source         = { git: '' }
  s.static_framework = true
  s.dependency 'ExpoModulesCore'
  s.frameworks     = 'AVFoundation', 'MediaPlayer', 'WebKit', 'AudioToolbox', 'CoreAudio', 'CoreMedia', 'CoreVideo',
                     'VideoToolbox', 'Metal', 'QuartzCore', 'IOSurface', 'Security', 'SystemConfiguration',
                     'CoreText', 'CoreGraphics', 'IOKit', 'OpenGLES'
  s.source_files   = '**/*.swift'
  s.user_target_xcconfig = {
    'LIBRARY_SEARCH_PATHS' => "$(inherited) \"#{libs}\"",
    'OTHER_LDFLAGS' => "$(inherited) #{link}",
  }
end
