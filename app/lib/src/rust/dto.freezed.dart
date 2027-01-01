// GENERATED CODE - DO NOT MODIFY BY HAND
// coverage:ignore-file
// ignore_for_file: type=lint, type=warning, deprecated_member_use, deprecated_member_use_from_same_package
// ignore_for_file: unused_element, deprecated_member_use, deprecated_member_use_from_same_package, use_function_type_syntax_for_parameters, unnecessary_const, avoid_init_to_null, invalid_override_different_default_values_named, prefer_expression_function_bodies, annotate_overrides, invalid_annotation_target, unnecessary_question_mark

part of 'dto.dart';

// **************************************************************************
// FreezedGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// dart format off
T _$identity<T>(T value) => value;
/// @nodoc
mixin _$CappingStatusDto {





@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is CappingStatusDto);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'CappingStatusDto()';
}


}

/// @nodoc
class $CappingStatusDtoCopyWith<$Res>  {
$CappingStatusDtoCopyWith(CappingStatusDto _, $Res Function(CappingStatusDto) __);
}


/// Adds pattern-matching-related methods to [CappingStatusDto].
extension CappingStatusDtoPatterns on CappingStatusDto {
/// A variant of `map` that fallback to returning `orElse`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeMap<TResult extends Object?>({TResult Function( CappingStatusDto_None value)?  none,TResult Function( CappingStatusDto_FirstWarning value)?  firstWarning,TResult Function( CappingStatusDto_SecondWarning value)?  secondWarning,TResult Function( CappingStatusDto_Capped value)?  capped,TResult Function( CappingStatusDto_Unknown value)?  unknown,required TResult orElse(),}){
final _that = this;
switch (_that) {
case CappingStatusDto_None() when none != null:
return none(_that);case CappingStatusDto_FirstWarning() when firstWarning != null:
return firstWarning(_that);case CappingStatusDto_SecondWarning() when secondWarning != null:
return secondWarning(_that);case CappingStatusDto_Capped() when capped != null:
return capped(_that);case CappingStatusDto_Unknown() when unknown != null:
return unknown(_that);case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// Callbacks receives the raw object, upcasted.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case final Subclass2 value:
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult map<TResult extends Object?>({required TResult Function( CappingStatusDto_None value)  none,required TResult Function( CappingStatusDto_FirstWarning value)  firstWarning,required TResult Function( CappingStatusDto_SecondWarning value)  secondWarning,required TResult Function( CappingStatusDto_Capped value)  capped,required TResult Function( CappingStatusDto_Unknown value)  unknown,}){
final _that = this;
switch (_that) {
case CappingStatusDto_None():
return none(_that);case CappingStatusDto_FirstWarning():
return firstWarning(_that);case CappingStatusDto_SecondWarning():
return secondWarning(_that);case CappingStatusDto_Capped():
return capped(_that);case CappingStatusDto_Unknown():
return unknown(_that);}
}
/// A variant of `map` that fallback to returning `null`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? mapOrNull<TResult extends Object?>({TResult? Function( CappingStatusDto_None value)?  none,TResult? Function( CappingStatusDto_FirstWarning value)?  firstWarning,TResult? Function( CappingStatusDto_SecondWarning value)?  secondWarning,TResult? Function( CappingStatusDto_Capped value)?  capped,TResult? Function( CappingStatusDto_Unknown value)?  unknown,}){
final _that = this;
switch (_that) {
case CappingStatusDto_None() when none != null:
return none(_that);case CappingStatusDto_FirstWarning() when firstWarning != null:
return firstWarning(_that);case CappingStatusDto_SecondWarning() when secondWarning != null:
return secondWarning(_that);case CappingStatusDto_Capped() when capped != null:
return capped(_that);case CappingStatusDto_Unknown() when unknown != null:
return unknown(_that);case _:
  return null;

}
}
/// A variant of `when` that fallback to an `orElse` callback.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeWhen<TResult extends Object?>({TResult Function()?  none,TResult Function()?  firstWarning,TResult Function()?  secondWarning,TResult Function()?  capped,TResult Function( String status)?  unknown,required TResult orElse(),}) {final _that = this;
switch (_that) {
case CappingStatusDto_None() when none != null:
return none();case CappingStatusDto_FirstWarning() when firstWarning != null:
return firstWarning();case CappingStatusDto_SecondWarning() when secondWarning != null:
return secondWarning();case CappingStatusDto_Capped() when capped != null:
return capped();case CappingStatusDto_Unknown() when unknown != null:
return unknown(_that.status);case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// As opposed to `map`, this offers destructuring.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case Subclass2(:final field2):
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult when<TResult extends Object?>({required TResult Function()  none,required TResult Function()  firstWarning,required TResult Function()  secondWarning,required TResult Function()  capped,required TResult Function( String status)  unknown,}) {final _that = this;
switch (_that) {
case CappingStatusDto_None():
return none();case CappingStatusDto_FirstWarning():
return firstWarning();case CappingStatusDto_SecondWarning():
return secondWarning();case CappingStatusDto_Capped():
return capped();case CappingStatusDto_Unknown():
return unknown(_that.status);}
}
/// A variant of `when` that fallback to returning `null`
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? whenOrNull<TResult extends Object?>({TResult? Function()?  none,TResult? Function()?  firstWarning,TResult? Function()?  secondWarning,TResult? Function()?  capped,TResult? Function( String status)?  unknown,}) {final _that = this;
switch (_that) {
case CappingStatusDto_None() when none != null:
return none();case CappingStatusDto_FirstWarning() when firstWarning != null:
return firstWarning();case CappingStatusDto_SecondWarning() when secondWarning != null:
return secondWarning();case CappingStatusDto_Capped() when capped != null:
return capped();case CappingStatusDto_Unknown() when unknown != null:
return unknown(_that.status);case _:
  return null;

}
}

}

/// @nodoc


class CappingStatusDto_None extends CappingStatusDto {
  const CappingStatusDto_None(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is CappingStatusDto_None);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'CappingStatusDto.none()';
}


}




/// @nodoc


class CappingStatusDto_FirstWarning extends CappingStatusDto {
  const CappingStatusDto_FirstWarning(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is CappingStatusDto_FirstWarning);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'CappingStatusDto.firstWarning()';
}


}




/// @nodoc


class CappingStatusDto_SecondWarning extends CappingStatusDto {
  const CappingStatusDto_SecondWarning(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is CappingStatusDto_SecondWarning);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'CappingStatusDto.secondWarning()';
}


}




/// @nodoc


class CappingStatusDto_Capped extends CappingStatusDto {
  const CappingStatusDto_Capped(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is CappingStatusDto_Capped);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'CappingStatusDto.capped()';
}


}




/// @nodoc


class CappingStatusDto_Unknown extends CappingStatusDto {
  const CappingStatusDto_Unknown({required this.status}): super._();
  

/// As WAHA sent it.
 final  String status;

/// Create a copy of CappingStatusDto
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$CappingStatusDto_UnknownCopyWith<CappingStatusDto_Unknown> get copyWith => _$CappingStatusDto_UnknownCopyWithImpl<CappingStatusDto_Unknown>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is CappingStatusDto_Unknown&&(identical(other.status, status) || other.status == status));
}


@override
int get hashCode {
    return Object.hash(runtimeType,status);
}

@override
String toString() {
    return 'CappingStatusDto.unknown(status: $status)';
}


}

/// @nodoc
abstract mixin class $CappingStatusDto_UnknownCopyWith<$Res> implements $CappingStatusDtoCopyWith<$Res> {
  factory $CappingStatusDto_UnknownCopyWith(CappingStatusDto_Unknown value, $Res Function(CappingStatusDto_Unknown) _then) = _$CappingStatusDto_UnknownCopyWithImpl;
@useResult
$Res call({
 String status
});




}
/// @nodoc
class _$CappingStatusDto_UnknownCopyWithImpl<$Res>
    implements $CappingStatusDto_UnknownCopyWith<$Res> {
  _$CappingStatusDto_UnknownCopyWithImpl(this._self, this._then);

  final CappingStatusDto_Unknown _self;
  final $Res Function(CappingStatusDto_Unknown) _then;

/// Create a copy of CappingStatusDto
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? status = null,}) {
  return _then(CappingStatusDto_Unknown(
status: null == status ? _self.status : status // ignore: cast_nullable_to_non_nullable
as String,
  ));
}


}

/// @nodoc
mixin _$ConnectionDto {





@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is ConnectionDto);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'ConnectionDto()';
}


}

/// @nodoc
class $ConnectionDtoCopyWith<$Res>  {
$ConnectionDtoCopyWith(ConnectionDto _, $Res Function(ConnectionDto) __);
}


/// Adds pattern-matching-related methods to [ConnectionDto].
extension ConnectionDtoPatterns on ConnectionDto {
/// A variant of `map` that fallback to returning `orElse`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeMap<TResult extends Object?>({TResult Function( ConnectionDto_NotStarted value)?  notStarted,TResult Function( ConnectionDto_Connecting value)?  connecting,TResult Function( ConnectionDto_Connected value)?  connected,TResult Function( ConnectionDto_Reconnecting value)?  reconnecting,TResult Function( ConnectionDto_AuthFailed value)?  authFailed,TResult Function( ConnectionDto_KeyMissing value)?  keyMissing,TResult Function( ConnectionDto_KeyUnavailable value)?  keyUnavailable,TResult Function( ConnectionDto_Unusable value)?  unusable,required TResult orElse(),}){
final _that = this;
switch (_that) {
case ConnectionDto_NotStarted() when notStarted != null:
return notStarted(_that);case ConnectionDto_Connecting() when connecting != null:
return connecting(_that);case ConnectionDto_Connected() when connected != null:
return connected(_that);case ConnectionDto_Reconnecting() when reconnecting != null:
return reconnecting(_that);case ConnectionDto_AuthFailed() when authFailed != null:
return authFailed(_that);case ConnectionDto_KeyMissing() when keyMissing != null:
return keyMissing(_that);case ConnectionDto_KeyUnavailable() when keyUnavailable != null:
return keyUnavailable(_that);case ConnectionDto_Unusable() when unusable != null:
return unusable(_that);case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// Callbacks receives the raw object, upcasted.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case final Subclass2 value:
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult map<TResult extends Object?>({required TResult Function( ConnectionDto_NotStarted value)  notStarted,required TResult Function( ConnectionDto_Connecting value)  connecting,required TResult Function( ConnectionDto_Connected value)  connected,required TResult Function( ConnectionDto_Reconnecting value)  reconnecting,required TResult Function( ConnectionDto_AuthFailed value)  authFailed,required TResult Function( ConnectionDto_KeyMissing value)  keyMissing,required TResult Function( ConnectionDto_KeyUnavailable value)  keyUnavailable,required TResult Function( ConnectionDto_Unusable value)  unusable,}){
final _that = this;
switch (_that) {
case ConnectionDto_NotStarted():
return notStarted(_that);case ConnectionDto_Connecting():
return connecting(_that);case ConnectionDto_Connected():
return connected(_that);case ConnectionDto_Reconnecting():
return reconnecting(_that);case ConnectionDto_AuthFailed():
return authFailed(_that);case ConnectionDto_KeyMissing():
return keyMissing(_that);case ConnectionDto_KeyUnavailable():
return keyUnavailable(_that);case ConnectionDto_Unusable():
return unusable(_that);}
}
/// A variant of `map` that fallback to returning `null`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? mapOrNull<TResult extends Object?>({TResult? Function( ConnectionDto_NotStarted value)?  notStarted,TResult? Function( ConnectionDto_Connecting value)?  connecting,TResult? Function( ConnectionDto_Connected value)?  connected,TResult? Function( ConnectionDto_Reconnecting value)?  reconnecting,TResult? Function( ConnectionDto_AuthFailed value)?  authFailed,TResult? Function( ConnectionDto_KeyMissing value)?  keyMissing,TResult? Function( ConnectionDto_KeyUnavailable value)?  keyUnavailable,TResult? Function( ConnectionDto_Unusable value)?  unusable,}){
final _that = this;
switch (_that) {
case ConnectionDto_NotStarted() when notStarted != null:
return notStarted(_that);case ConnectionDto_Connecting() when connecting != null:
return connecting(_that);case ConnectionDto_Connected() when connected != null:
return connected(_that);case ConnectionDto_Reconnecting() when reconnecting != null:
return reconnecting(_that);case ConnectionDto_AuthFailed() when authFailed != null:
return authFailed(_that);case ConnectionDto_KeyMissing() when keyMissing != null:
return keyMissing(_that);case ConnectionDto_KeyUnavailable() when keyUnavailable != null:
return keyUnavailable(_that);case ConnectionDto_Unusable() when unusable != null:
return unusable(_that);case _:
  return null;

}
}
/// A variant of `when` that fallback to an `orElse` callback.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeWhen<TResult extends Object?>({TResult Function()?  notStarted,TResult Function()?  connecting,TResult Function()?  connected,TResult Function( int attempt,  DisconnectReasonDto reason)?  reconnecting,TResult Function()?  authFailed,TResult Function()?  keyMissing,TResult Function( KeyProblemDto problem)?  keyUnavailable,TResult Function()?  unusable,required TResult orElse(),}) {final _that = this;
switch (_that) {
case ConnectionDto_NotStarted() when notStarted != null:
return notStarted();case ConnectionDto_Connecting() when connecting != null:
return connecting();case ConnectionDto_Connected() when connected != null:
return connected();case ConnectionDto_Reconnecting() when reconnecting != null:
return reconnecting(_that.attempt,_that.reason);case ConnectionDto_AuthFailed() when authFailed != null:
return authFailed();case ConnectionDto_KeyMissing() when keyMissing != null:
return keyMissing();case ConnectionDto_KeyUnavailable() when keyUnavailable != null:
return keyUnavailable(_that.problem);case ConnectionDto_Unusable() when unusable != null:
return unusable();case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// As opposed to `map`, this offers destructuring.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case Subclass2(:final field2):
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult when<TResult extends Object?>({required TResult Function()  notStarted,required TResult Function()  connecting,required TResult Function()  connected,required TResult Function( int attempt,  DisconnectReasonDto reason)  reconnecting,required TResult Function()  authFailed,required TResult Function()  keyMissing,required TResult Function( KeyProblemDto problem)  keyUnavailable,required TResult Function()  unusable,}) {final _that = this;
switch (_that) {
case ConnectionDto_NotStarted():
return notStarted();case ConnectionDto_Connecting():
return connecting();case ConnectionDto_Connected():
return connected();case ConnectionDto_Reconnecting():
return reconnecting(_that.attempt,_that.reason);case ConnectionDto_AuthFailed():
return authFailed();case ConnectionDto_KeyMissing():
return keyMissing();case ConnectionDto_KeyUnavailable():
return keyUnavailable(_that.problem);case ConnectionDto_Unusable():
return unusable();}
}
/// A variant of `when` that fallback to returning `null`
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? whenOrNull<TResult extends Object?>({TResult? Function()?  notStarted,TResult? Function()?  connecting,TResult? Function()?  connected,TResult? Function( int attempt,  DisconnectReasonDto reason)?  reconnecting,TResult? Function()?  authFailed,TResult? Function()?  keyMissing,TResult? Function( KeyProblemDto problem)?  keyUnavailable,TResult? Function()?  unusable,}) {final _that = this;
switch (_that) {
case ConnectionDto_NotStarted() when notStarted != null:
return notStarted();case ConnectionDto_Connecting() when connecting != null:
return connecting();case ConnectionDto_Connected() when connected != null:
return connected();case ConnectionDto_Reconnecting() when reconnecting != null:
return reconnecting(_that.attempt,_that.reason);case ConnectionDto_AuthFailed() when authFailed != null:
return authFailed();case ConnectionDto_KeyMissing() when keyMissing != null:
return keyMissing();case ConnectionDto_KeyUnavailable() when keyUnavailable != null:
return keyUnavailable(_that.problem);case ConnectionDto_Unusable() when unusable != null:
return unusable();case _:
  return null;

}
}

}

/// @nodoc


class ConnectionDto_NotStarted extends ConnectionDto {
  const ConnectionDto_NotStarted(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is ConnectionDto_NotStarted);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'ConnectionDto.notStarted()';
}


}




/// @nodoc


class ConnectionDto_Connecting extends ConnectionDto {
  const ConnectionDto_Connecting(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is ConnectionDto_Connecting);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'ConnectionDto.connecting()';
}


}




/// @nodoc


class ConnectionDto_Connected extends ConnectionDto {
  const ConnectionDto_Connected(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is ConnectionDto_Connected);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'ConnectionDto.connected()';
}


}




/// @nodoc


class ConnectionDto_Reconnecting extends ConnectionDto {
  const ConnectionDto_Reconnecting({required this.attempt, required this.reason}): super._();
  

/// Which try in a row comes next, from 1.
 final  int attempt;
/// Why the last one failed.
 final  DisconnectReasonDto reason;

/// Create a copy of ConnectionDto
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$ConnectionDto_ReconnectingCopyWith<ConnectionDto_Reconnecting> get copyWith => _$ConnectionDto_ReconnectingCopyWithImpl<ConnectionDto_Reconnecting>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is ConnectionDto_Reconnecting&&(identical(other.attempt, attempt) || other.attempt == attempt)&&(identical(other.reason, reason) || other.reason == reason));
}


@override
int get hashCode {
    return Object.hash(runtimeType,attempt,reason);
}

@override
String toString() {
    return 'ConnectionDto.reconnecting(attempt: $attempt, reason: $reason)';
}


}

/// @nodoc
abstract mixin class $ConnectionDto_ReconnectingCopyWith<$Res> implements $ConnectionDtoCopyWith<$Res> {
  factory $ConnectionDto_ReconnectingCopyWith(ConnectionDto_Reconnecting value, $Res Function(ConnectionDto_Reconnecting) _then) = _$ConnectionDto_ReconnectingCopyWithImpl;
@useResult
$Res call({
 int attempt, DisconnectReasonDto reason
});


$DisconnectReasonDtoCopyWith<$Res> get reason;

}
/// @nodoc
class _$ConnectionDto_ReconnectingCopyWithImpl<$Res>
    implements $ConnectionDto_ReconnectingCopyWith<$Res> {
  _$ConnectionDto_ReconnectingCopyWithImpl(this._self, this._then);

  final ConnectionDto_Reconnecting _self;
  final $Res Function(ConnectionDto_Reconnecting) _then;

/// Create a copy of ConnectionDto
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? attempt = null,Object? reason = null,}) {
  return _then(ConnectionDto_Reconnecting(
attempt: null == attempt ? _self.attempt : attempt // ignore: cast_nullable_to_non_nullable
as int,reason: null == reason ? _self.reason : reason // ignore: cast_nullable_to_non_nullable
as DisconnectReasonDto,
  ));
}

/// Create a copy of ConnectionDto
/// with the given fields replaced by the non-null parameter values.
@override
@pragma('vm:prefer-inline')
$DisconnectReasonDtoCopyWith<$Res> get reason {
  
  return $DisconnectReasonDtoCopyWith<$Res>(_self.reason, (value) {
    return _then(_self.copyWith(reason: value));
  });
}
}

/// @nodoc


class ConnectionDto_AuthFailed extends ConnectionDto {
  const ConnectionDto_AuthFailed(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is ConnectionDto_AuthFailed);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'ConnectionDto.authFailed()';
}


}




/// @nodoc


class ConnectionDto_KeyMissing extends ConnectionDto {
  const ConnectionDto_KeyMissing(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is ConnectionDto_KeyMissing);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'ConnectionDto.keyMissing()';
}


}




/// @nodoc


class ConnectionDto_KeyUnavailable extends ConnectionDto {
  const ConnectionDto_KeyUnavailable({required this.problem}): super._();
  

/// What to do about it.
 final  KeyProblemDto problem;

/// Create a copy of ConnectionDto
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$ConnectionDto_KeyUnavailableCopyWith<ConnectionDto_KeyUnavailable> get copyWith => _$ConnectionDto_KeyUnavailableCopyWithImpl<ConnectionDto_KeyUnavailable>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is ConnectionDto_KeyUnavailable&&(identical(other.problem, problem) || other.problem == problem));
}


@override
int get hashCode {
    return Object.hash(runtimeType,problem);
}

@override
String toString() {
    return 'ConnectionDto.keyUnavailable(problem: $problem)';
}


}

/// @nodoc
abstract mixin class $ConnectionDto_KeyUnavailableCopyWith<$Res> implements $ConnectionDtoCopyWith<$Res> {
  factory $ConnectionDto_KeyUnavailableCopyWith(ConnectionDto_KeyUnavailable value, $Res Function(ConnectionDto_KeyUnavailable) _then) = _$ConnectionDto_KeyUnavailableCopyWithImpl;
@useResult
$Res call({
 KeyProblemDto problem
});




}
/// @nodoc
class _$ConnectionDto_KeyUnavailableCopyWithImpl<$Res>
    implements $ConnectionDto_KeyUnavailableCopyWith<$Res> {
  _$ConnectionDto_KeyUnavailableCopyWithImpl(this._self, this._then);

  final ConnectionDto_KeyUnavailable _self;
  final $Res Function(ConnectionDto_KeyUnavailable) _then;

/// Create a copy of ConnectionDto
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? problem = null,}) {
  return _then(ConnectionDto_KeyUnavailable(
problem: null == problem ? _self.problem : problem // ignore: cast_nullable_to_non_nullable
as KeyProblemDto,
  ));
}


}

/// @nodoc


class ConnectionDto_Unusable extends ConnectionDto {
  const ConnectionDto_Unusable(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is ConnectionDto_Unusable);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'ConnectionDto.unusable()';
}


}




/// @nodoc
mixin _$DisconnectReasonDto {





@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is DisconnectReasonDto);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'DisconnectReasonDto()';
}


}

/// @nodoc
class $DisconnectReasonDtoCopyWith<$Res>  {
$DisconnectReasonDtoCopyWith(DisconnectReasonDto _, $Res Function(DisconnectReasonDto) __);
}


/// Adds pattern-matching-related methods to [DisconnectReasonDto].
extension DisconnectReasonDtoPatterns on DisconnectReasonDto {
/// A variant of `map` that fallback to returning `orElse`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeMap<TResult extends Object?>({TResult Function( DisconnectReasonDto_Unauthorized value)?  unauthorized,TResult Function( DisconnectReasonDto_Forbidden value)?  forbidden,TResult Function( DisconnectReasonDto_Rejected value)?  rejected,TResult Function( DisconnectReasonDto_Closed value)?  closed,TResult Function( DisconnectReasonDto_TimedOut value)?  timedOut,TResult Function( DisconnectReasonDto_Network value)?  network,TResult Function( DisconnectReasonDto_Reopening value)?  reopening,required TResult orElse(),}){
final _that = this;
switch (_that) {
case DisconnectReasonDto_Unauthorized() when unauthorized != null:
return unauthorized(_that);case DisconnectReasonDto_Forbidden() when forbidden != null:
return forbidden(_that);case DisconnectReasonDto_Rejected() when rejected != null:
return rejected(_that);case DisconnectReasonDto_Closed() when closed != null:
return closed(_that);case DisconnectReasonDto_TimedOut() when timedOut != null:
return timedOut(_that);case DisconnectReasonDto_Network() when network != null:
return network(_that);case DisconnectReasonDto_Reopening() when reopening != null:
return reopening(_that);case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// Callbacks receives the raw object, upcasted.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case final Subclass2 value:
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult map<TResult extends Object?>({required TResult Function( DisconnectReasonDto_Unauthorized value)  unauthorized,required TResult Function( DisconnectReasonDto_Forbidden value)  forbidden,required TResult Function( DisconnectReasonDto_Rejected value)  rejected,required TResult Function( DisconnectReasonDto_Closed value)  closed,required TResult Function( DisconnectReasonDto_TimedOut value)  timedOut,required TResult Function( DisconnectReasonDto_Network value)  network,required TResult Function( DisconnectReasonDto_Reopening value)  reopening,}){
final _that = this;
switch (_that) {
case DisconnectReasonDto_Unauthorized():
return unauthorized(_that);case DisconnectReasonDto_Forbidden():
return forbidden(_that);case DisconnectReasonDto_Rejected():
return rejected(_that);case DisconnectReasonDto_Closed():
return closed(_that);case DisconnectReasonDto_TimedOut():
return timedOut(_that);case DisconnectReasonDto_Network():
return network(_that);case DisconnectReasonDto_Reopening():
return reopening(_that);}
}
/// A variant of `map` that fallback to returning `null`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? mapOrNull<TResult extends Object?>({TResult? Function( DisconnectReasonDto_Unauthorized value)?  unauthorized,TResult? Function( DisconnectReasonDto_Forbidden value)?  forbidden,TResult? Function( DisconnectReasonDto_Rejected value)?  rejected,TResult? Function( DisconnectReasonDto_Closed value)?  closed,TResult? Function( DisconnectReasonDto_TimedOut value)?  timedOut,TResult? Function( DisconnectReasonDto_Network value)?  network,TResult? Function( DisconnectReasonDto_Reopening value)?  reopening,}){
final _that = this;
switch (_that) {
case DisconnectReasonDto_Unauthorized() when unauthorized != null:
return unauthorized(_that);case DisconnectReasonDto_Forbidden() when forbidden != null:
return forbidden(_that);case DisconnectReasonDto_Rejected() when rejected != null:
return rejected(_that);case DisconnectReasonDto_Closed() when closed != null:
return closed(_that);case DisconnectReasonDto_TimedOut() when timedOut != null:
return timedOut(_that);case DisconnectReasonDto_Network() when network != null:
return network(_that);case DisconnectReasonDto_Reopening() when reopening != null:
return reopening(_that);case _:
  return null;

}
}
/// A variant of `when` that fallback to an `orElse` callback.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeWhen<TResult extends Object?>({TResult Function()?  unauthorized,TResult Function()?  forbidden,TResult Function( int status)?  rejected,TResult Function( int code)?  closed,TResult Function()?  timedOut,TResult Function()?  network,TResult Function()?  reopening,required TResult orElse(),}) {final _that = this;
switch (_that) {
case DisconnectReasonDto_Unauthorized() when unauthorized != null:
return unauthorized();case DisconnectReasonDto_Forbidden() when forbidden != null:
return forbidden();case DisconnectReasonDto_Rejected() when rejected != null:
return rejected(_that.status);case DisconnectReasonDto_Closed() when closed != null:
return closed(_that.code);case DisconnectReasonDto_TimedOut() when timedOut != null:
return timedOut();case DisconnectReasonDto_Network() when network != null:
return network();case DisconnectReasonDto_Reopening() when reopening != null:
return reopening();case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// As opposed to `map`, this offers destructuring.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case Subclass2(:final field2):
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult when<TResult extends Object?>({required TResult Function()  unauthorized,required TResult Function()  forbidden,required TResult Function( int status)  rejected,required TResult Function( int code)  closed,required TResult Function()  timedOut,required TResult Function()  network,required TResult Function()  reopening,}) {final _that = this;
switch (_that) {
case DisconnectReasonDto_Unauthorized():
return unauthorized();case DisconnectReasonDto_Forbidden():
return forbidden();case DisconnectReasonDto_Rejected():
return rejected(_that.status);case DisconnectReasonDto_Closed():
return closed(_that.code);case DisconnectReasonDto_TimedOut():
return timedOut();case DisconnectReasonDto_Network():
return network();case DisconnectReasonDto_Reopening():
return reopening();}
}
/// A variant of `when` that fallback to returning `null`
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? whenOrNull<TResult extends Object?>({TResult? Function()?  unauthorized,TResult? Function()?  forbidden,TResult? Function( int status)?  rejected,TResult? Function( int code)?  closed,TResult? Function()?  timedOut,TResult? Function()?  network,TResult? Function()?  reopening,}) {final _that = this;
switch (_that) {
case DisconnectReasonDto_Unauthorized() when unauthorized != null:
return unauthorized();case DisconnectReasonDto_Forbidden() when forbidden != null:
return forbidden();case DisconnectReasonDto_Rejected() when rejected != null:
return rejected(_that.status);case DisconnectReasonDto_Closed() when closed != null:
return closed(_that.code);case DisconnectReasonDto_TimedOut() when timedOut != null:
return timedOut();case DisconnectReasonDto_Network() when network != null:
return network();case DisconnectReasonDto_Reopening() when reopening != null:
return reopening();case _:
  return null;

}
}

}

/// @nodoc


class DisconnectReasonDto_Unauthorized extends DisconnectReasonDto {
  const DisconnectReasonDto_Unauthorized(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is DisconnectReasonDto_Unauthorized);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'DisconnectReasonDto.unauthorized()';
}


}




/// @nodoc


class DisconnectReasonDto_Forbidden extends DisconnectReasonDto {
  const DisconnectReasonDto_Forbidden(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is DisconnectReasonDto_Forbidden);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'DisconnectReasonDto.forbidden()';
}


}




/// @nodoc


class DisconnectReasonDto_Rejected extends DisconnectReasonDto {
  const DisconnectReasonDto_Rejected({required this.status}): super._();
  

/// The HTTP status.
 final  int status;

/// Create a copy of DisconnectReasonDto
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$DisconnectReasonDto_RejectedCopyWith<DisconnectReasonDto_Rejected> get copyWith => _$DisconnectReasonDto_RejectedCopyWithImpl<DisconnectReasonDto_Rejected>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is DisconnectReasonDto_Rejected&&(identical(other.status, status) || other.status == status));
}


@override
int get hashCode {
    return Object.hash(runtimeType,status);
}

@override
String toString() {
    return 'DisconnectReasonDto.rejected(status: $status)';
}


}

/// @nodoc
abstract mixin class $DisconnectReasonDto_RejectedCopyWith<$Res> implements $DisconnectReasonDtoCopyWith<$Res> {
  factory $DisconnectReasonDto_RejectedCopyWith(DisconnectReasonDto_Rejected value, $Res Function(DisconnectReasonDto_Rejected) _then) = _$DisconnectReasonDto_RejectedCopyWithImpl;
@useResult
$Res call({
 int status
});




}
/// @nodoc
class _$DisconnectReasonDto_RejectedCopyWithImpl<$Res>
    implements $DisconnectReasonDto_RejectedCopyWith<$Res> {
  _$DisconnectReasonDto_RejectedCopyWithImpl(this._self, this._then);

  final DisconnectReasonDto_Rejected _self;
  final $Res Function(DisconnectReasonDto_Rejected) _then;

/// Create a copy of DisconnectReasonDto
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? status = null,}) {
  return _then(DisconnectReasonDto_Rejected(
status: null == status ? _self.status : status // ignore: cast_nullable_to_non_nullable
as int,
  ));
}


}

/// @nodoc


class DisconnectReasonDto_Closed extends DisconnectReasonDto {
  const DisconnectReasonDto_Closed({required this.code}): super._();
  

/// The WebSocket close code; 1005 when there was none.
 final  int code;

/// Create a copy of DisconnectReasonDto
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$DisconnectReasonDto_ClosedCopyWith<DisconnectReasonDto_Closed> get copyWith => _$DisconnectReasonDto_ClosedCopyWithImpl<DisconnectReasonDto_Closed>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is DisconnectReasonDto_Closed&&(identical(other.code, code) || other.code == code));
}


@override
int get hashCode {
    return Object.hash(runtimeType,code);
}

@override
String toString() {
    return 'DisconnectReasonDto.closed(code: $code)';
}


}

/// @nodoc
abstract mixin class $DisconnectReasonDto_ClosedCopyWith<$Res> implements $DisconnectReasonDtoCopyWith<$Res> {
  factory $DisconnectReasonDto_ClosedCopyWith(DisconnectReasonDto_Closed value, $Res Function(DisconnectReasonDto_Closed) _then) = _$DisconnectReasonDto_ClosedCopyWithImpl;
@useResult
$Res call({
 int code
});




}
/// @nodoc
class _$DisconnectReasonDto_ClosedCopyWithImpl<$Res>
    implements $DisconnectReasonDto_ClosedCopyWith<$Res> {
  _$DisconnectReasonDto_ClosedCopyWithImpl(this._self, this._then);

  final DisconnectReasonDto_Closed _self;
  final $Res Function(DisconnectReasonDto_Closed) _then;

/// Create a copy of DisconnectReasonDto
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? code = null,}) {
  return _then(DisconnectReasonDto_Closed(
code: null == code ? _self.code : code // ignore: cast_nullable_to_non_nullable
as int,
  ));
}


}

/// @nodoc


class DisconnectReasonDto_TimedOut extends DisconnectReasonDto {
  const DisconnectReasonDto_TimedOut(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is DisconnectReasonDto_TimedOut);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'DisconnectReasonDto.timedOut()';
}


}




/// @nodoc


class DisconnectReasonDto_Network extends DisconnectReasonDto {
  const DisconnectReasonDto_Network(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is DisconnectReasonDto_Network);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'DisconnectReasonDto.network()';
}


}




/// @nodoc


class DisconnectReasonDto_Reopening extends DisconnectReasonDto {
  const DisconnectReasonDto_Reopening(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is DisconnectReasonDto_Reopening);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'DisconnectReasonDto.reopening()';
}


}




/// @nodoc
mixin _$FailedEventDto {





@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is FailedEventDto);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'FailedEventDto()';
}


}

/// @nodoc
class $FailedEventDtoCopyWith<$Res>  {
$FailedEventDtoCopyWith(FailedEventDto _, $Res Function(FailedEventDto) __);
}


/// Adds pattern-matching-related methods to [FailedEventDto].
extension FailedEventDtoPatterns on FailedEventDto {
/// A variant of `map` that fallback to returning `orElse`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeMap<TResult extends Object?>({TResult Function( FailedEventDto_LoggedOut value)?  loggedOut,TResult Function( FailedEventDto_TemporaryBan value)?  temporaryBan,TResult Function( FailedEventDto_ClientOutdated value)?  clientOutdated,TResult Function( FailedEventDto_StreamReplaced value)?  streamReplaced,TResult Function( FailedEventDto_ConnectFailure value)?  connectFailure,TResult Function( FailedEventDto_CatRefreshError value)?  catRefreshError,TResult Function( FailedEventDto_Unknown value)?  unknown,required TResult orElse(),}){
final _that = this;
switch (_that) {
case FailedEventDto_LoggedOut() when loggedOut != null:
return loggedOut(_that);case FailedEventDto_TemporaryBan() when temporaryBan != null:
return temporaryBan(_that);case FailedEventDto_ClientOutdated() when clientOutdated != null:
return clientOutdated(_that);case FailedEventDto_StreamReplaced() when streamReplaced != null:
return streamReplaced(_that);case FailedEventDto_ConnectFailure() when connectFailure != null:
return connectFailure(_that);case FailedEventDto_CatRefreshError() when catRefreshError != null:
return catRefreshError(_that);case FailedEventDto_Unknown() when unknown != null:
return unknown(_that);case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// Callbacks receives the raw object, upcasted.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case final Subclass2 value:
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult map<TResult extends Object?>({required TResult Function( FailedEventDto_LoggedOut value)  loggedOut,required TResult Function( FailedEventDto_TemporaryBan value)  temporaryBan,required TResult Function( FailedEventDto_ClientOutdated value)  clientOutdated,required TResult Function( FailedEventDto_StreamReplaced value)  streamReplaced,required TResult Function( FailedEventDto_ConnectFailure value)  connectFailure,required TResult Function( FailedEventDto_CatRefreshError value)  catRefreshError,required TResult Function( FailedEventDto_Unknown value)  unknown,}){
final _that = this;
switch (_that) {
case FailedEventDto_LoggedOut():
return loggedOut(_that);case FailedEventDto_TemporaryBan():
return temporaryBan(_that);case FailedEventDto_ClientOutdated():
return clientOutdated(_that);case FailedEventDto_StreamReplaced():
return streamReplaced(_that);case FailedEventDto_ConnectFailure():
return connectFailure(_that);case FailedEventDto_CatRefreshError():
return catRefreshError(_that);case FailedEventDto_Unknown():
return unknown(_that);}
}
/// A variant of `map` that fallback to returning `null`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? mapOrNull<TResult extends Object?>({TResult? Function( FailedEventDto_LoggedOut value)?  loggedOut,TResult? Function( FailedEventDto_TemporaryBan value)?  temporaryBan,TResult? Function( FailedEventDto_ClientOutdated value)?  clientOutdated,TResult? Function( FailedEventDto_StreamReplaced value)?  streamReplaced,TResult? Function( FailedEventDto_ConnectFailure value)?  connectFailure,TResult? Function( FailedEventDto_CatRefreshError value)?  catRefreshError,TResult? Function( FailedEventDto_Unknown value)?  unknown,}){
final _that = this;
switch (_that) {
case FailedEventDto_LoggedOut() when loggedOut != null:
return loggedOut(_that);case FailedEventDto_TemporaryBan() when temporaryBan != null:
return temporaryBan(_that);case FailedEventDto_ClientOutdated() when clientOutdated != null:
return clientOutdated(_that);case FailedEventDto_StreamReplaced() when streamReplaced != null:
return streamReplaced(_that);case FailedEventDto_ConnectFailure() when connectFailure != null:
return connectFailure(_that);case FailedEventDto_CatRefreshError() when catRefreshError != null:
return catRefreshError(_that);case FailedEventDto_Unknown() when unknown != null:
return unknown(_that);case _:
  return null;

}
}
/// A variant of `when` that fallback to an `orElse` callback.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeWhen<TResult extends Object?>({TResult Function()?  loggedOut,TResult Function()?  temporaryBan,TResult Function()?  clientOutdated,TResult Function()?  streamReplaced,TResult Function()?  connectFailure,TResult Function()?  catRefreshError,TResult Function( String event)?  unknown,required TResult orElse(),}) {final _that = this;
switch (_that) {
case FailedEventDto_LoggedOut() when loggedOut != null:
return loggedOut();case FailedEventDto_TemporaryBan() when temporaryBan != null:
return temporaryBan();case FailedEventDto_ClientOutdated() when clientOutdated != null:
return clientOutdated();case FailedEventDto_StreamReplaced() when streamReplaced != null:
return streamReplaced();case FailedEventDto_ConnectFailure() when connectFailure != null:
return connectFailure();case FailedEventDto_CatRefreshError() when catRefreshError != null:
return catRefreshError();case FailedEventDto_Unknown() when unknown != null:
return unknown(_that.event);case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// As opposed to `map`, this offers destructuring.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case Subclass2(:final field2):
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult when<TResult extends Object?>({required TResult Function()  loggedOut,required TResult Function()  temporaryBan,required TResult Function()  clientOutdated,required TResult Function()  streamReplaced,required TResult Function()  connectFailure,required TResult Function()  catRefreshError,required TResult Function( String event)  unknown,}) {final _that = this;
switch (_that) {
case FailedEventDto_LoggedOut():
return loggedOut();case FailedEventDto_TemporaryBan():
return temporaryBan();case FailedEventDto_ClientOutdated():
return clientOutdated();case FailedEventDto_StreamReplaced():
return streamReplaced();case FailedEventDto_ConnectFailure():
return connectFailure();case FailedEventDto_CatRefreshError():
return catRefreshError();case FailedEventDto_Unknown():
return unknown(_that.event);}
}
/// A variant of `when` that fallback to returning `null`
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? whenOrNull<TResult extends Object?>({TResult? Function()?  loggedOut,TResult? Function()?  temporaryBan,TResult? Function()?  clientOutdated,TResult? Function()?  streamReplaced,TResult? Function()?  connectFailure,TResult? Function()?  catRefreshError,TResult? Function( String event)?  unknown,}) {final _that = this;
switch (_that) {
case FailedEventDto_LoggedOut() when loggedOut != null:
return loggedOut();case FailedEventDto_TemporaryBan() when temporaryBan != null:
return temporaryBan();case FailedEventDto_ClientOutdated() when clientOutdated != null:
return clientOutdated();case FailedEventDto_StreamReplaced() when streamReplaced != null:
return streamReplaced();case FailedEventDto_ConnectFailure() when connectFailure != null:
return connectFailure();case FailedEventDto_CatRefreshError() when catRefreshError != null:
return catRefreshError();case FailedEventDto_Unknown() when unknown != null:
return unknown(_that.event);case _:
  return null;

}
}

}

/// @nodoc


class FailedEventDto_LoggedOut extends FailedEventDto {
  const FailedEventDto_LoggedOut(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is FailedEventDto_LoggedOut);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'FailedEventDto.loggedOut()';
}


}




/// @nodoc


class FailedEventDto_TemporaryBan extends FailedEventDto {
  const FailedEventDto_TemporaryBan(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is FailedEventDto_TemporaryBan);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'FailedEventDto.temporaryBan()';
}


}




/// @nodoc


class FailedEventDto_ClientOutdated extends FailedEventDto {
  const FailedEventDto_ClientOutdated(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is FailedEventDto_ClientOutdated);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'FailedEventDto.clientOutdated()';
}


}




/// @nodoc


class FailedEventDto_StreamReplaced extends FailedEventDto {
  const FailedEventDto_StreamReplaced(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is FailedEventDto_StreamReplaced);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'FailedEventDto.streamReplaced()';
}


}




/// @nodoc


class FailedEventDto_ConnectFailure extends FailedEventDto {
  const FailedEventDto_ConnectFailure(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is FailedEventDto_ConnectFailure);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'FailedEventDto.connectFailure()';
}


}




/// @nodoc


class FailedEventDto_CatRefreshError extends FailedEventDto {
  const FailedEventDto_CatRefreshError(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is FailedEventDto_CatRefreshError);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'FailedEventDto.catRefreshError()';
}


}




/// @nodoc


class FailedEventDto_Unknown extends FailedEventDto {
  const FailedEventDto_Unknown({required this.event}): super._();
  

/// As the engine sent it.
 final  String event;

/// Create a copy of FailedEventDto
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$FailedEventDto_UnknownCopyWith<FailedEventDto_Unknown> get copyWith => _$FailedEventDto_UnknownCopyWithImpl<FailedEventDto_Unknown>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is FailedEventDto_Unknown&&(identical(other.event, event) || other.event == event));
}


@override
int get hashCode {
    return Object.hash(runtimeType,event);
}

@override
String toString() {
    return 'FailedEventDto.unknown(event: $event)';
}


}

/// @nodoc
abstract mixin class $FailedEventDto_UnknownCopyWith<$Res> implements $FailedEventDtoCopyWith<$Res> {
  factory $FailedEventDto_UnknownCopyWith(FailedEventDto_Unknown value, $Res Function(FailedEventDto_Unknown) _then) = _$FailedEventDto_UnknownCopyWithImpl;
@useResult
$Res call({
 String event
});




}
/// @nodoc
class _$FailedEventDto_UnknownCopyWithImpl<$Res>
    implements $FailedEventDto_UnknownCopyWith<$Res> {
  _$FailedEventDto_UnknownCopyWithImpl(this._self, this._then);

  final FailedEventDto_Unknown _self;
  final $Res Function(FailedEventDto_Unknown) _then;

/// Create a copy of FailedEventDto
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? event = null,}) {
  return _then(FailedEventDto_Unknown(
event: null == event ? _self.event : event // ignore: cast_nullable_to_non_nullable
as String,
  ));
}


}

/// @nodoc
mixin _$GroupUnavailableDto {





@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is GroupUnavailableDto);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'GroupUnavailableDto()';
}


}

/// @nodoc
class $GroupUnavailableDtoCopyWith<$Res>  {
$GroupUnavailableDtoCopyWith(GroupUnavailableDto _, $Res Function(GroupUnavailableDto) __);
}


/// Adds pattern-matching-related methods to [GroupUnavailableDto].
extension GroupUnavailableDtoPatterns on GroupUnavailableDto {
/// A variant of `map` that fallback to returning `orElse`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeMap<TResult extends Object?>({TResult Function( GroupUnavailableDto_NotSupported value)?  notSupported,TResult Function( GroupUnavailableDto_Network value)?  network,TResult Function( GroupUnavailableDto_Server value)?  server,required TResult orElse(),}){
final _that = this;
switch (_that) {
case GroupUnavailableDto_NotSupported() when notSupported != null:
return notSupported(_that);case GroupUnavailableDto_Network() when network != null:
return network(_that);case GroupUnavailableDto_Server() when server != null:
return server(_that);case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// Callbacks receives the raw object, upcasted.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case final Subclass2 value:
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult map<TResult extends Object?>({required TResult Function( GroupUnavailableDto_NotSupported value)  notSupported,required TResult Function( GroupUnavailableDto_Network value)  network,required TResult Function( GroupUnavailableDto_Server value)  server,}){
final _that = this;
switch (_that) {
case GroupUnavailableDto_NotSupported():
return notSupported(_that);case GroupUnavailableDto_Network():
return network(_that);case GroupUnavailableDto_Server():
return server(_that);}
}
/// A variant of `map` that fallback to returning `null`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? mapOrNull<TResult extends Object?>({TResult? Function( GroupUnavailableDto_NotSupported value)?  notSupported,TResult? Function( GroupUnavailableDto_Network value)?  network,TResult? Function( GroupUnavailableDto_Server value)?  server,}){
final _that = this;
switch (_that) {
case GroupUnavailableDto_NotSupported() when notSupported != null:
return notSupported(_that);case GroupUnavailableDto_Network() when network != null:
return network(_that);case GroupUnavailableDto_Server() when server != null:
return server(_that);case _:
  return null;

}
}
/// A variant of `when` that fallback to an `orElse` callback.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeWhen<TResult extends Object?>({TResult Function()?  notSupported,TResult Function()?  network,TResult Function( int? status)?  server,required TResult orElse(),}) {final _that = this;
switch (_that) {
case GroupUnavailableDto_NotSupported() when notSupported != null:
return notSupported();case GroupUnavailableDto_Network() when network != null:
return network();case GroupUnavailableDto_Server() when server != null:
return server(_that.status);case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// As opposed to `map`, this offers destructuring.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case Subclass2(:final field2):
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult when<TResult extends Object?>({required TResult Function()  notSupported,required TResult Function()  network,required TResult Function( int? status)  server,}) {final _that = this;
switch (_that) {
case GroupUnavailableDto_NotSupported():
return notSupported();case GroupUnavailableDto_Network():
return network();case GroupUnavailableDto_Server():
return server(_that.status);}
}
/// A variant of `when` that fallback to returning `null`
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? whenOrNull<TResult extends Object?>({TResult? Function()?  notSupported,TResult? Function()?  network,TResult? Function( int? status)?  server,}) {final _that = this;
switch (_that) {
case GroupUnavailableDto_NotSupported() when notSupported != null:
return notSupported();case GroupUnavailableDto_Network() when network != null:
return network();case GroupUnavailableDto_Server() when server != null:
return server(_that.status);case _:
  return null;

}
}

}

/// @nodoc


class GroupUnavailableDto_NotSupported extends GroupUnavailableDto {
  const GroupUnavailableDto_NotSupported(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is GroupUnavailableDto_NotSupported);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'GroupUnavailableDto.notSupported()';
}


}




/// @nodoc


class GroupUnavailableDto_Network extends GroupUnavailableDto {
  const GroupUnavailableDto_Network(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is GroupUnavailableDto_Network);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'GroupUnavailableDto.network()';
}


}




/// @nodoc


class GroupUnavailableDto_Server extends GroupUnavailableDto {
  const GroupUnavailableDto_Server({this.status}): super._();
  

/// The HTTP status, when there was one.
 final  int? status;

/// Create a copy of GroupUnavailableDto
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$GroupUnavailableDto_ServerCopyWith<GroupUnavailableDto_Server> get copyWith => _$GroupUnavailableDto_ServerCopyWithImpl<GroupUnavailableDto_Server>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is GroupUnavailableDto_Server&&(identical(other.status, status) || other.status == status));
}


@override
int get hashCode {
    return Object.hash(runtimeType,status);
}

@override
String toString() {
    return 'GroupUnavailableDto.server(status: $status)';
}


}

/// @nodoc
abstract mixin class $GroupUnavailableDto_ServerCopyWith<$Res> implements $GroupUnavailableDtoCopyWith<$Res> {
  factory $GroupUnavailableDto_ServerCopyWith(GroupUnavailableDto_Server value, $Res Function(GroupUnavailableDto_Server) _then) = _$GroupUnavailableDto_ServerCopyWithImpl;
@useResult
$Res call({
 int? status
});




}
/// @nodoc
class _$GroupUnavailableDto_ServerCopyWithImpl<$Res>
    implements $GroupUnavailableDto_ServerCopyWith<$Res> {
  _$GroupUnavailableDto_ServerCopyWithImpl(this._self, this._then);

  final GroupUnavailableDto_Server _self;
  final $Res Function(GroupUnavailableDto_Server) _then;

/// Create a copy of GroupUnavailableDto
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? status = freezed,}) {
  return _then(GroupUnavailableDto_Server(
status: freezed == status ? _self.status : status // ignore: cast_nullable_to_non_nullable
as int?,
  ));
}


}

/// @nodoc
mixin _$KeyScopeDto {





@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is KeyScopeDto);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'KeyScopeDto()';
}


}

/// @nodoc
class $KeyScopeDtoCopyWith<$Res>  {
$KeyScopeDtoCopyWith(KeyScopeDto _, $Res Function(KeyScopeDto) __);
}


/// Adds pattern-matching-related methods to [KeyScopeDto].
extension KeyScopeDtoPatterns on KeyScopeDto {
/// A variant of `map` that fallback to returning `orElse`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeMap<TResult extends Object?>({TResult Function( KeyScopeDto_Admin value)?  admin,TResult Function( KeyScopeDto_Session value)?  session,required TResult orElse(),}){
final _that = this;
switch (_that) {
case KeyScopeDto_Admin() when admin != null:
return admin(_that);case KeyScopeDto_Session() when session != null:
return session(_that);case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// Callbacks receives the raw object, upcasted.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case final Subclass2 value:
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult map<TResult extends Object?>({required TResult Function( KeyScopeDto_Admin value)  admin,required TResult Function( KeyScopeDto_Session value)  session,}){
final _that = this;
switch (_that) {
case KeyScopeDto_Admin():
return admin(_that);case KeyScopeDto_Session():
return session(_that);}
}
/// A variant of `map` that fallback to returning `null`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? mapOrNull<TResult extends Object?>({TResult? Function( KeyScopeDto_Admin value)?  admin,TResult? Function( KeyScopeDto_Session value)?  session,}){
final _that = this;
switch (_that) {
case KeyScopeDto_Admin() when admin != null:
return admin(_that);case KeyScopeDto_Session() when session != null:
return session(_that);case _:
  return null;

}
}
/// A variant of `when` that fallback to an `orElse` callback.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeWhen<TResult extends Object?>({TResult Function()?  admin,TResult Function( String name)?  session,required TResult orElse(),}) {final _that = this;
switch (_that) {
case KeyScopeDto_Admin() when admin != null:
return admin();case KeyScopeDto_Session() when session != null:
return session(_that.name);case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// As opposed to `map`, this offers destructuring.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case Subclass2(:final field2):
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult when<TResult extends Object?>({required TResult Function()  admin,required TResult Function( String name)  session,}) {final _that = this;
switch (_that) {
case KeyScopeDto_Admin():
return admin();case KeyScopeDto_Session():
return session(_that.name);}
}
/// A variant of `when` that fallback to returning `null`
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? whenOrNull<TResult extends Object?>({TResult? Function()?  admin,TResult? Function( String name)?  session,}) {final _that = this;
switch (_that) {
case KeyScopeDto_Admin() when admin != null:
return admin();case KeyScopeDto_Session() when session != null:
return session(_that.name);case _:
  return null;

}
}

}

/// @nodoc


class KeyScopeDto_Admin extends KeyScopeDto {
  const KeyScopeDto_Admin(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is KeyScopeDto_Admin);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'KeyScopeDto.admin()';
}


}




/// @nodoc


class KeyScopeDto_Session extends KeyScopeDto {
  const KeyScopeDto_Session({required this.name}): super._();
  

/// Its name.
 final  String name;

/// Create a copy of KeyScopeDto
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$KeyScopeDto_SessionCopyWith<KeyScopeDto_Session> get copyWith => _$KeyScopeDto_SessionCopyWithImpl<KeyScopeDto_Session>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is KeyScopeDto_Session&&(identical(other.name, name) || other.name == name));
}


@override
int get hashCode {
    return Object.hash(runtimeType,name);
}

@override
String toString() {
    return 'KeyScopeDto.session(name: $name)';
}


}

/// @nodoc
abstract mixin class $KeyScopeDto_SessionCopyWith<$Res> implements $KeyScopeDtoCopyWith<$Res> {
  factory $KeyScopeDto_SessionCopyWith(KeyScopeDto_Session value, $Res Function(KeyScopeDto_Session) _then) = _$KeyScopeDto_SessionCopyWithImpl;
@useResult
$Res call({
 String name
});




}
/// @nodoc
class _$KeyScopeDto_SessionCopyWithImpl<$Res>
    implements $KeyScopeDto_SessionCopyWith<$Res> {
  _$KeyScopeDto_SessionCopyWithImpl(this._self, this._then);

  final KeyScopeDto_Session _self;
  final $Res Function(KeyScopeDto_Session) _then;

/// Create a copy of KeyScopeDto
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? name = null,}) {
  return _then(KeyScopeDto_Session(
name: null == name ? _self.name : name // ignore: cast_nullable_to_non_nullable
as String,
  ));
}


}

/// @nodoc
mixin _$SessionActionDto {





@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is SessionActionDto);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'SessionActionDto()';
}


}

/// @nodoc
class $SessionActionDtoCopyWith<$Res>  {
$SessionActionDtoCopyWith(SessionActionDto _, $Res Function(SessionActionDto) __);
}


/// Adds pattern-matching-related methods to [SessionActionDto].
extension SessionActionDtoPatterns on SessionActionDto {
/// A variant of `map` that fallback to returning `orElse`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeMap<TResult extends Object?>({TResult Function( SessionActionDto_Start value)?  start,TResult Function( SessionActionDto_Stop value)?  stop,TResult Function( SessionActionDto_Restart value)?  restart,TResult Function( SessionActionDto_Logout value)?  logout,TResult Function( SessionActionDto_Delete value)?  delete,required TResult orElse(),}){
final _that = this;
switch (_that) {
case SessionActionDto_Start() when start != null:
return start(_that);case SessionActionDto_Stop() when stop != null:
return stop(_that);case SessionActionDto_Restart() when restart != null:
return restart(_that);case SessionActionDto_Logout() when logout != null:
return logout(_that);case SessionActionDto_Delete() when delete != null:
return delete(_that);case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// Callbacks receives the raw object, upcasted.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case final Subclass2 value:
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult map<TResult extends Object?>({required TResult Function( SessionActionDto_Start value)  start,required TResult Function( SessionActionDto_Stop value)  stop,required TResult Function( SessionActionDto_Restart value)  restart,required TResult Function( SessionActionDto_Logout value)  logout,required TResult Function( SessionActionDto_Delete value)  delete,}){
final _that = this;
switch (_that) {
case SessionActionDto_Start():
return start(_that);case SessionActionDto_Stop():
return stop(_that);case SessionActionDto_Restart():
return restart(_that);case SessionActionDto_Logout():
return logout(_that);case SessionActionDto_Delete():
return delete(_that);}
}
/// A variant of `map` that fallback to returning `null`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? mapOrNull<TResult extends Object?>({TResult? Function( SessionActionDto_Start value)?  start,TResult? Function( SessionActionDto_Stop value)?  stop,TResult? Function( SessionActionDto_Restart value)?  restart,TResult? Function( SessionActionDto_Logout value)?  logout,TResult? Function( SessionActionDto_Delete value)?  delete,}){
final _that = this;
switch (_that) {
case SessionActionDto_Start() when start != null:
return start(_that);case SessionActionDto_Stop() when stop != null:
return stop(_that);case SessionActionDto_Restart() when restart != null:
return restart(_that);case SessionActionDto_Logout() when logout != null:
return logout(_that);case SessionActionDto_Delete() when delete != null:
return delete(_that);case _:
  return null;

}
}
/// A variant of `when` that fallback to an `orElse` callback.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeWhen<TResult extends Object?>({TResult Function()?  start,TResult Function()?  stop,TResult Function()?  restart,TResult Function( bool purgeApps)?  logout,TResult Function()?  delete,required TResult orElse(),}) {final _that = this;
switch (_that) {
case SessionActionDto_Start() when start != null:
return start();case SessionActionDto_Stop() when stop != null:
return stop();case SessionActionDto_Restart() when restart != null:
return restart();case SessionActionDto_Logout() when logout != null:
return logout(_that.purgeApps);case SessionActionDto_Delete() when delete != null:
return delete();case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// As opposed to `map`, this offers destructuring.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case Subclass2(:final field2):
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult when<TResult extends Object?>({required TResult Function()  start,required TResult Function()  stop,required TResult Function()  restart,required TResult Function( bool purgeApps)  logout,required TResult Function()  delete,}) {final _that = this;
switch (_that) {
case SessionActionDto_Start():
return start();case SessionActionDto_Stop():
return stop();case SessionActionDto_Restart():
return restart();case SessionActionDto_Logout():
return logout(_that.purgeApps);case SessionActionDto_Delete():
return delete();}
}
/// A variant of `when` that fallback to returning `null`
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? whenOrNull<TResult extends Object?>({TResult? Function()?  start,TResult? Function()?  stop,TResult? Function()?  restart,TResult? Function( bool purgeApps)?  logout,TResult? Function()?  delete,}) {final _that = this;
switch (_that) {
case SessionActionDto_Start() when start != null:
return start();case SessionActionDto_Stop() when stop != null:
return stop();case SessionActionDto_Restart() when restart != null:
return restart();case SessionActionDto_Logout() when logout != null:
return logout(_that.purgeApps);case SessionActionDto_Delete() when delete != null:
return delete();case _:
  return null;

}
}

}

/// @nodoc


class SessionActionDto_Start extends SessionActionDto {
  const SessionActionDto_Start(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is SessionActionDto_Start);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'SessionActionDto.start()';
}


}




/// @nodoc


class SessionActionDto_Stop extends SessionActionDto {
  const SessionActionDto_Stop(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is SessionActionDto_Stop);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'SessionActionDto.stop()';
}


}




/// @nodoc


class SessionActionDto_Restart extends SessionActionDto {
  const SessionActionDto_Restart(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is SessionActionDto_Restart);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'SessionActionDto.restart()';
}


}




/// @nodoc


class SessionActionDto_Logout extends SessionActionDto {
  const SessionActionDto_Logout({required this.purgeApps}): super._();
  

/// Also delete what the session's apps stored. From WAHA 2026.8.2.
 final  bool purgeApps;

/// Create a copy of SessionActionDto
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$SessionActionDto_LogoutCopyWith<SessionActionDto_Logout> get copyWith => _$SessionActionDto_LogoutCopyWithImpl<SessionActionDto_Logout>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is SessionActionDto_Logout&&(identical(other.purgeApps, purgeApps) || other.purgeApps == purgeApps));
}


@override
int get hashCode {
    return Object.hash(runtimeType,purgeApps);
}

@override
String toString() {
    return 'SessionActionDto.logout(purgeApps: $purgeApps)';
}


}

/// @nodoc
abstract mixin class $SessionActionDto_LogoutCopyWith<$Res> implements $SessionActionDtoCopyWith<$Res> {
  factory $SessionActionDto_LogoutCopyWith(SessionActionDto_Logout value, $Res Function(SessionActionDto_Logout) _then) = _$SessionActionDto_LogoutCopyWithImpl;
@useResult
$Res call({
 bool purgeApps
});




}
/// @nodoc
class _$SessionActionDto_LogoutCopyWithImpl<$Res>
    implements $SessionActionDto_LogoutCopyWith<$Res> {
  _$SessionActionDto_LogoutCopyWithImpl(this._self, this._then);

  final SessionActionDto_Logout _self;
  final $Res Function(SessionActionDto_Logout) _then;

/// Create a copy of SessionActionDto
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? purgeApps = null,}) {
  return _then(SessionActionDto_Logout(
purgeApps: null == purgeApps ? _self.purgeApps : purgeApps // ignore: cast_nullable_to_non_nullable
as bool,
  ));
}


}

/// @nodoc


class SessionActionDto_Delete extends SessionActionDto {
  const SessionActionDto_Delete(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is SessionActionDto_Delete);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'SessionActionDto.delete()';
}


}




/// @nodoc
mixin _$SessionStatusDto {





@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is SessionStatusDto);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'SessionStatusDto()';
}


}

/// @nodoc
class $SessionStatusDtoCopyWith<$Res>  {
$SessionStatusDtoCopyWith(SessionStatusDto _, $Res Function(SessionStatusDto) __);
}


/// Adds pattern-matching-related methods to [SessionStatusDto].
extension SessionStatusDtoPatterns on SessionStatusDto {
/// A variant of `map` that fallback to returning `orElse`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeMap<TResult extends Object?>({TResult Function( SessionStatusDto_Stopped value)?  stopped,TResult Function( SessionStatusDto_Starting value)?  starting,TResult Function( SessionStatusDto_ScanQrCode value)?  scanQrCode,TResult Function( SessionStatusDto_PasskeyRequired value)?  passkeyRequired,TResult Function( SessionStatusDto_PasskeyConfirmationRequired value)?  passkeyConfirmationRequired,TResult Function( SessionStatusDto_Working value)?  working,TResult Function( SessionStatusDto_Failed value)?  failed,TResult Function( SessionStatusDto_Unknown value)?  unknown,required TResult orElse(),}){
final _that = this;
switch (_that) {
case SessionStatusDto_Stopped() when stopped != null:
return stopped(_that);case SessionStatusDto_Starting() when starting != null:
return starting(_that);case SessionStatusDto_ScanQrCode() when scanQrCode != null:
return scanQrCode(_that);case SessionStatusDto_PasskeyRequired() when passkeyRequired != null:
return passkeyRequired(_that);case SessionStatusDto_PasskeyConfirmationRequired() when passkeyConfirmationRequired != null:
return passkeyConfirmationRequired(_that);case SessionStatusDto_Working() when working != null:
return working(_that);case SessionStatusDto_Failed() when failed != null:
return failed(_that);case SessionStatusDto_Unknown() when unknown != null:
return unknown(_that);case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// Callbacks receives the raw object, upcasted.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case final Subclass2 value:
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult map<TResult extends Object?>({required TResult Function( SessionStatusDto_Stopped value)  stopped,required TResult Function( SessionStatusDto_Starting value)  starting,required TResult Function( SessionStatusDto_ScanQrCode value)  scanQrCode,required TResult Function( SessionStatusDto_PasskeyRequired value)  passkeyRequired,required TResult Function( SessionStatusDto_PasskeyConfirmationRequired value)  passkeyConfirmationRequired,required TResult Function( SessionStatusDto_Working value)  working,required TResult Function( SessionStatusDto_Failed value)  failed,required TResult Function( SessionStatusDto_Unknown value)  unknown,}){
final _that = this;
switch (_that) {
case SessionStatusDto_Stopped():
return stopped(_that);case SessionStatusDto_Starting():
return starting(_that);case SessionStatusDto_ScanQrCode():
return scanQrCode(_that);case SessionStatusDto_PasskeyRequired():
return passkeyRequired(_that);case SessionStatusDto_PasskeyConfirmationRequired():
return passkeyConfirmationRequired(_that);case SessionStatusDto_Working():
return working(_that);case SessionStatusDto_Failed():
return failed(_that);case SessionStatusDto_Unknown():
return unknown(_that);}
}
/// A variant of `map` that fallback to returning `null`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? mapOrNull<TResult extends Object?>({TResult? Function( SessionStatusDto_Stopped value)?  stopped,TResult? Function( SessionStatusDto_Starting value)?  starting,TResult? Function( SessionStatusDto_ScanQrCode value)?  scanQrCode,TResult? Function( SessionStatusDto_PasskeyRequired value)?  passkeyRequired,TResult? Function( SessionStatusDto_PasskeyConfirmationRequired value)?  passkeyConfirmationRequired,TResult? Function( SessionStatusDto_Working value)?  working,TResult? Function( SessionStatusDto_Failed value)?  failed,TResult? Function( SessionStatusDto_Unknown value)?  unknown,}){
final _that = this;
switch (_that) {
case SessionStatusDto_Stopped() when stopped != null:
return stopped(_that);case SessionStatusDto_Starting() when starting != null:
return starting(_that);case SessionStatusDto_ScanQrCode() when scanQrCode != null:
return scanQrCode(_that);case SessionStatusDto_PasskeyRequired() when passkeyRequired != null:
return passkeyRequired(_that);case SessionStatusDto_PasskeyConfirmationRequired() when passkeyConfirmationRequired != null:
return passkeyConfirmationRequired(_that);case SessionStatusDto_Working() when working != null:
return working(_that);case SessionStatusDto_Failed() when failed != null:
return failed(_that);case SessionStatusDto_Unknown() when unknown != null:
return unknown(_that);case _:
  return null;

}
}
/// A variant of `when` that fallback to an `orElse` callback.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeWhen<TResult extends Object?>({TResult Function()?  stopped,TResult Function()?  starting,TResult Function()?  scanQrCode,TResult Function()?  passkeyRequired,TResult Function()?  passkeyConfirmationRequired,TResult Function()?  working,TResult Function()?  failed,TResult Function( String status)?  unknown,required TResult orElse(),}) {final _that = this;
switch (_that) {
case SessionStatusDto_Stopped() when stopped != null:
return stopped();case SessionStatusDto_Starting() when starting != null:
return starting();case SessionStatusDto_ScanQrCode() when scanQrCode != null:
return scanQrCode();case SessionStatusDto_PasskeyRequired() when passkeyRequired != null:
return passkeyRequired();case SessionStatusDto_PasskeyConfirmationRequired() when passkeyConfirmationRequired != null:
return passkeyConfirmationRequired();case SessionStatusDto_Working() when working != null:
return working();case SessionStatusDto_Failed() when failed != null:
return failed();case SessionStatusDto_Unknown() when unknown != null:
return unknown(_that.status);case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// As opposed to `map`, this offers destructuring.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case Subclass2(:final field2):
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult when<TResult extends Object?>({required TResult Function()  stopped,required TResult Function()  starting,required TResult Function()  scanQrCode,required TResult Function()  passkeyRequired,required TResult Function()  passkeyConfirmationRequired,required TResult Function()  working,required TResult Function()  failed,required TResult Function( String status)  unknown,}) {final _that = this;
switch (_that) {
case SessionStatusDto_Stopped():
return stopped();case SessionStatusDto_Starting():
return starting();case SessionStatusDto_ScanQrCode():
return scanQrCode();case SessionStatusDto_PasskeyRequired():
return passkeyRequired();case SessionStatusDto_PasskeyConfirmationRequired():
return passkeyConfirmationRequired();case SessionStatusDto_Working():
return working();case SessionStatusDto_Failed():
return failed();case SessionStatusDto_Unknown():
return unknown(_that.status);}
}
/// A variant of `when` that fallback to returning `null`
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? whenOrNull<TResult extends Object?>({TResult? Function()?  stopped,TResult? Function()?  starting,TResult? Function()?  scanQrCode,TResult? Function()?  passkeyRequired,TResult? Function()?  passkeyConfirmationRequired,TResult? Function()?  working,TResult? Function()?  failed,TResult? Function( String status)?  unknown,}) {final _that = this;
switch (_that) {
case SessionStatusDto_Stopped() when stopped != null:
return stopped();case SessionStatusDto_Starting() when starting != null:
return starting();case SessionStatusDto_ScanQrCode() when scanQrCode != null:
return scanQrCode();case SessionStatusDto_PasskeyRequired() when passkeyRequired != null:
return passkeyRequired();case SessionStatusDto_PasskeyConfirmationRequired() when passkeyConfirmationRequired != null:
return passkeyConfirmationRequired();case SessionStatusDto_Working() when working != null:
return working();case SessionStatusDto_Failed() when failed != null:
return failed();case SessionStatusDto_Unknown() when unknown != null:
return unknown(_that.status);case _:
  return null;

}
}

}

/// @nodoc


class SessionStatusDto_Stopped extends SessionStatusDto {
  const SessionStatusDto_Stopped(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is SessionStatusDto_Stopped);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'SessionStatusDto.stopped()';
}


}




/// @nodoc


class SessionStatusDto_Starting extends SessionStatusDto {
  const SessionStatusDto_Starting(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is SessionStatusDto_Starting);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'SessionStatusDto.starting()';
}


}




/// @nodoc


class SessionStatusDto_ScanQrCode extends SessionStatusDto {
  const SessionStatusDto_ScanQrCode(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is SessionStatusDto_ScanQrCode);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'SessionStatusDto.scanQrCode()';
}


}




/// @nodoc


class SessionStatusDto_PasskeyRequired extends SessionStatusDto {
  const SessionStatusDto_PasskeyRequired(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is SessionStatusDto_PasskeyRequired);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'SessionStatusDto.passkeyRequired()';
}


}




/// @nodoc


class SessionStatusDto_PasskeyConfirmationRequired extends SessionStatusDto {
  const SessionStatusDto_PasskeyConfirmationRequired(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is SessionStatusDto_PasskeyConfirmationRequired);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'SessionStatusDto.passkeyConfirmationRequired()';
}


}




/// @nodoc


class SessionStatusDto_Working extends SessionStatusDto {
  const SessionStatusDto_Working(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is SessionStatusDto_Working);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'SessionStatusDto.working()';
}


}




/// @nodoc


class SessionStatusDto_Failed extends SessionStatusDto {
  const SessionStatusDto_Failed(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is SessionStatusDto_Failed);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'SessionStatusDto.failed()';
}


}




/// @nodoc


class SessionStatusDto_Unknown extends SessionStatusDto {
  const SessionStatusDto_Unknown({required this.status}): super._();
  

/// As WAHA sent it.
 final  String status;

/// Create a copy of SessionStatusDto
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$SessionStatusDto_UnknownCopyWith<SessionStatusDto_Unknown> get copyWith => _$SessionStatusDto_UnknownCopyWithImpl<SessionStatusDto_Unknown>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is SessionStatusDto_Unknown&&(identical(other.status, status) || other.status == status));
}


@override
int get hashCode {
    return Object.hash(runtimeType,status);
}

@override
String toString() {
    return 'SessionStatusDto.unknown(status: $status)';
}


}

/// @nodoc
abstract mixin class $SessionStatusDto_UnknownCopyWith<$Res> implements $SessionStatusDtoCopyWith<$Res> {
  factory $SessionStatusDto_UnknownCopyWith(SessionStatusDto_Unknown value, $Res Function(SessionStatusDto_Unknown) _then) = _$SessionStatusDto_UnknownCopyWithImpl;
@useResult
$Res call({
 String status
});




}
/// @nodoc
class _$SessionStatusDto_UnknownCopyWithImpl<$Res>
    implements $SessionStatusDto_UnknownCopyWith<$Res> {
  _$SessionStatusDto_UnknownCopyWithImpl(this._self, this._then);

  final SessionStatusDto_Unknown _self;
  final $Res Function(SessionStatusDto_Unknown) _then;

/// Create a copy of SessionStatusDto
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? status = null,}) {
  return _then(SessionStatusDto_Unknown(
status: null == status ? _self.status : status // ignore: cast_nullable_to_non_nullable
as String,
  ));
}


}

/// @nodoc
mixin _$StatusDataDto {





@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is StatusDataDto);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'StatusDataDto()';
}


}

/// @nodoc
class $StatusDataDtoCopyWith<$Res>  {
$StatusDataDtoCopyWith(StatusDataDto _, $Res Function(StatusDataDto) __);
}


/// Adds pattern-matching-related methods to [StatusDataDto].
extension StatusDataDtoPatterns on StatusDataDto {
/// A variant of `map` that fallback to returning `orElse`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeMap<TResult extends Object?>({TResult Function( StatusDataDto_None value)?  none,TResult Function( StatusDataDto_PasskeyConfirmation value)?  passkeyConfirmation,TResult Function( StatusDataDto_Restricted value)?  restricted,TResult Function( StatusDataDto_Failed value)?  failed,required TResult orElse(),}){
final _that = this;
switch (_that) {
case StatusDataDto_None() when none != null:
return none(_that);case StatusDataDto_PasskeyConfirmation() when passkeyConfirmation != null:
return passkeyConfirmation(_that);case StatusDataDto_Restricted() when restricted != null:
return restricted(_that);case StatusDataDto_Failed() when failed != null:
return failed(_that);case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// Callbacks receives the raw object, upcasted.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case final Subclass2 value:
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult map<TResult extends Object?>({required TResult Function( StatusDataDto_None value)  none,required TResult Function( StatusDataDto_PasskeyConfirmation value)  passkeyConfirmation,required TResult Function( StatusDataDto_Restricted value)  restricted,required TResult Function( StatusDataDto_Failed value)  failed,}){
final _that = this;
switch (_that) {
case StatusDataDto_None():
return none(_that);case StatusDataDto_PasskeyConfirmation():
return passkeyConfirmation(_that);case StatusDataDto_Restricted():
return restricted(_that);case StatusDataDto_Failed():
return failed(_that);}
}
/// A variant of `map` that fallback to returning `null`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? mapOrNull<TResult extends Object?>({TResult? Function( StatusDataDto_None value)?  none,TResult? Function( StatusDataDto_PasskeyConfirmation value)?  passkeyConfirmation,TResult? Function( StatusDataDto_Restricted value)?  restricted,TResult? Function( StatusDataDto_Failed value)?  failed,}){
final _that = this;
switch (_that) {
case StatusDataDto_None() when none != null:
return none(_that);case StatusDataDto_PasskeyConfirmation() when passkeyConfirmation != null:
return passkeyConfirmation(_that);case StatusDataDto_Restricted() when restricted != null:
return restricted(_that);case StatusDataDto_Failed() when failed != null:
return failed(_that);case _:
  return null;

}
}
/// A variant of `when` that fallback to an `orElse` callback.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeWhen<TResult extends Object?>({TResult Function()?  none,TResult Function( String code)?  passkeyConfirmation,TResult Function( ReachoutTimelockDto? reachoutTimelock,  MessageCappingDto? messageCapping)?  restricted,TResult Function( FailedReasonDto? reason)?  failed,required TResult orElse(),}) {final _that = this;
switch (_that) {
case StatusDataDto_None() when none != null:
return none();case StatusDataDto_PasskeyConfirmation() when passkeyConfirmation != null:
return passkeyConfirmation(_that.code);case StatusDataDto_Restricted() when restricted != null:
return restricted(_that.reachoutTimelock,_that.messageCapping);case StatusDataDto_Failed() when failed != null:
return failed(_that.reason);case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// As opposed to `map`, this offers destructuring.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case Subclass2(:final field2):
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult when<TResult extends Object?>({required TResult Function()  none,required TResult Function( String code)  passkeyConfirmation,required TResult Function( ReachoutTimelockDto? reachoutTimelock,  MessageCappingDto? messageCapping)  restricted,required TResult Function( FailedReasonDto? reason)  failed,}) {final _that = this;
switch (_that) {
case StatusDataDto_None():
return none();case StatusDataDto_PasskeyConfirmation():
return passkeyConfirmation(_that.code);case StatusDataDto_Restricted():
return restricted(_that.reachoutTimelock,_that.messageCapping);case StatusDataDto_Failed():
return failed(_that.reason);}
}
/// A variant of `when` that fallback to returning `null`
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? whenOrNull<TResult extends Object?>({TResult? Function()?  none,TResult? Function( String code)?  passkeyConfirmation,TResult? Function( ReachoutTimelockDto? reachoutTimelock,  MessageCappingDto? messageCapping)?  restricted,TResult? Function( FailedReasonDto? reason)?  failed,}) {final _that = this;
switch (_that) {
case StatusDataDto_None() when none != null:
return none();case StatusDataDto_PasskeyConfirmation() when passkeyConfirmation != null:
return passkeyConfirmation(_that.code);case StatusDataDto_Restricted() when restricted != null:
return restricted(_that.reachoutTimelock,_that.messageCapping);case StatusDataDto_Failed() when failed != null:
return failed(_that.reason);case _:
  return null;

}
}

}

/// @nodoc


class StatusDataDto_None extends StatusDataDto {
  const StatusDataDto_None(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is StatusDataDto_None);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'StatusDataDto.none()';
}


}




/// @nodoc


class StatusDataDto_PasskeyConfirmation extends StatusDataDto {
  const StatusDataDto_PasskeyConfirmation({required this.code}): super._();
  

/// The code to compare with the phone. Show it, never log it.
 final  String code;

/// Create a copy of StatusDataDto
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$StatusDataDto_PasskeyConfirmationCopyWith<StatusDataDto_PasskeyConfirmation> get copyWith => _$StatusDataDto_PasskeyConfirmationCopyWithImpl<StatusDataDto_PasskeyConfirmation>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is StatusDataDto_PasskeyConfirmation&&(identical(other.code, code) || other.code == code));
}


@override
int get hashCode {
    return Object.hash(runtimeType,code);
}

@override
String toString() {
    return 'StatusDataDto.passkeyConfirmation(code: $code)';
}


}

/// @nodoc
abstract mixin class $StatusDataDto_PasskeyConfirmationCopyWith<$Res> implements $StatusDataDtoCopyWith<$Res> {
  factory $StatusDataDto_PasskeyConfirmationCopyWith(StatusDataDto_PasskeyConfirmation value, $Res Function(StatusDataDto_PasskeyConfirmation) _then) = _$StatusDataDto_PasskeyConfirmationCopyWithImpl;
@useResult
$Res call({
 String code
});




}
/// @nodoc
class _$StatusDataDto_PasskeyConfirmationCopyWithImpl<$Res>
    implements $StatusDataDto_PasskeyConfirmationCopyWith<$Res> {
  _$StatusDataDto_PasskeyConfirmationCopyWithImpl(this._self, this._then);

  final StatusDataDto_PasskeyConfirmation _self;
  final $Res Function(StatusDataDto_PasskeyConfirmation) _then;

/// Create a copy of StatusDataDto
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? code = null,}) {
  return _then(StatusDataDto_PasskeyConfirmation(
code: null == code ? _self.code : code // ignore: cast_nullable_to_non_nullable
as String,
  ));
}


}

/// @nodoc


class StatusDataDto_Restricted extends StatusDataDto {
  const StatusDataDto_Restricted({this.reachoutTimelock, this.messageCapping}): super._();
  

/// Messages to new contacts are blocked for a while (463).
 final  ReachoutTimelockDto? reachoutTimelock;
/// There is a quota for new contacts (475).
 final  MessageCappingDto? messageCapping;

/// Create a copy of StatusDataDto
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$StatusDataDto_RestrictedCopyWith<StatusDataDto_Restricted> get copyWith => _$StatusDataDto_RestrictedCopyWithImpl<StatusDataDto_Restricted>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is StatusDataDto_Restricted&&(identical(other.reachoutTimelock, reachoutTimelock) || other.reachoutTimelock == reachoutTimelock)&&(identical(other.messageCapping, messageCapping) || other.messageCapping == messageCapping));
}


@override
int get hashCode {
    return Object.hash(runtimeType,reachoutTimelock,messageCapping);
}

@override
String toString() {
    return 'StatusDataDto.restricted(reachoutTimelock: $reachoutTimelock, messageCapping: $messageCapping)';
}


}

/// @nodoc
abstract mixin class $StatusDataDto_RestrictedCopyWith<$Res> implements $StatusDataDtoCopyWith<$Res> {
  factory $StatusDataDto_RestrictedCopyWith(StatusDataDto_Restricted value, $Res Function(StatusDataDto_Restricted) _then) = _$StatusDataDto_RestrictedCopyWithImpl;
@useResult
$Res call({
 ReachoutTimelockDto? reachoutTimelock, MessageCappingDto? messageCapping
});




}
/// @nodoc
class _$StatusDataDto_RestrictedCopyWithImpl<$Res>
    implements $StatusDataDto_RestrictedCopyWith<$Res> {
  _$StatusDataDto_RestrictedCopyWithImpl(this._self, this._then);

  final StatusDataDto_Restricted _self;
  final $Res Function(StatusDataDto_Restricted) _then;

/// Create a copy of StatusDataDto
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? reachoutTimelock = freezed,Object? messageCapping = freezed,}) {
  return _then(StatusDataDto_Restricted(
reachoutTimelock: freezed == reachoutTimelock ? _self.reachoutTimelock : reachoutTimelock // ignore: cast_nullable_to_non_nullable
as ReachoutTimelockDto?,messageCapping: freezed == messageCapping ? _self.messageCapping : messageCapping // ignore: cast_nullable_to_non_nullable
as MessageCappingDto?,
  ));
}


}

/// @nodoc


class StatusDataDto_Failed extends StatusDataDto {
  const StatusDataDto_Failed({this.reason}): super._();
  

/// Why, when the engine said it.
 final  FailedReasonDto? reason;

/// Create a copy of StatusDataDto
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$StatusDataDto_FailedCopyWith<StatusDataDto_Failed> get copyWith => _$StatusDataDto_FailedCopyWithImpl<StatusDataDto_Failed>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is StatusDataDto_Failed&&(identical(other.reason, reason) || other.reason == reason));
}


@override
int get hashCode {
    return Object.hash(runtimeType,reason);
}

@override
String toString() {
    return 'StatusDataDto.failed(reason: $reason)';
}


}

/// @nodoc
abstract mixin class $StatusDataDto_FailedCopyWith<$Res> implements $StatusDataDtoCopyWith<$Res> {
  factory $StatusDataDto_FailedCopyWith(StatusDataDto_Failed value, $Res Function(StatusDataDto_Failed) _then) = _$StatusDataDto_FailedCopyWithImpl;
@useResult
$Res call({
 FailedReasonDto? reason
});




}
/// @nodoc
class _$StatusDataDto_FailedCopyWithImpl<$Res>
    implements $StatusDataDto_FailedCopyWith<$Res> {
  _$StatusDataDto_FailedCopyWithImpl(this._self, this._then);

  final StatusDataDto_Failed _self;
  final $Res Function(StatusDataDto_Failed) _then;

/// Create a copy of StatusDataDto
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? reason = freezed,}) {
  return _then(StatusDataDto_Failed(
reason: freezed == reason ? _self.reason : reason // ignore: cast_nullable_to_non_nullable
as FailedReasonDto?,
  ));
}


}

/// @nodoc
mixin _$SupportDto {





@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is SupportDto);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'SupportDto()';
}


}

/// @nodoc
class $SupportDtoCopyWith<$Res>  {
$SupportDtoCopyWith(SupportDto _, $Res Function(SupportDto) __);
}


/// Adds pattern-matching-related methods to [SupportDto].
extension SupportDtoPatterns on SupportDto {
/// A variant of `map` that fallback to returning `orElse`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeMap<TResult extends Object?>({TResult Function( SupportDto_Yes value)?  yes,TResult Function( SupportDto_No value)?  no,TResult Function( SupportDto_Unknown value)?  unknown,required TResult orElse(),}){
final _that = this;
switch (_that) {
case SupportDto_Yes() when yes != null:
return yes(_that);case SupportDto_No() when no != null:
return no(_that);case SupportDto_Unknown() when unknown != null:
return unknown(_that);case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// Callbacks receives the raw object, upcasted.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case final Subclass2 value:
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult map<TResult extends Object?>({required TResult Function( SupportDto_Yes value)  yes,required TResult Function( SupportDto_No value)  no,required TResult Function( SupportDto_Unknown value)  unknown,}){
final _that = this;
switch (_that) {
case SupportDto_Yes():
return yes(_that);case SupportDto_No():
return no(_that);case SupportDto_Unknown():
return unknown(_that);}
}
/// A variant of `map` that fallback to returning `null`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? mapOrNull<TResult extends Object?>({TResult? Function( SupportDto_Yes value)?  yes,TResult? Function( SupportDto_No value)?  no,TResult? Function( SupportDto_Unknown value)?  unknown,}){
final _that = this;
switch (_that) {
case SupportDto_Yes() when yes != null:
return yes(_that);case SupportDto_No() when no != null:
return no(_that);case SupportDto_Unknown() when unknown != null:
return unknown(_that);case _:
  return null;

}
}
/// A variant of `when` that fallback to an `orElse` callback.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeWhen<TResult extends Object?>({TResult Function()?  yes,TResult Function( UnsupportedReasonDto reason)?  no,TResult Function()?  unknown,required TResult orElse(),}) {final _that = this;
switch (_that) {
case SupportDto_Yes() when yes != null:
return yes();case SupportDto_No() when no != null:
return no(_that.reason);case SupportDto_Unknown() when unknown != null:
return unknown();case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// As opposed to `map`, this offers destructuring.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case Subclass2(:final field2):
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult when<TResult extends Object?>({required TResult Function()  yes,required TResult Function( UnsupportedReasonDto reason)  no,required TResult Function()  unknown,}) {final _that = this;
switch (_that) {
case SupportDto_Yes():
return yes();case SupportDto_No():
return no(_that.reason);case SupportDto_Unknown():
return unknown();}
}
/// A variant of `when` that fallback to returning `null`
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? whenOrNull<TResult extends Object?>({TResult? Function()?  yes,TResult? Function( UnsupportedReasonDto reason)?  no,TResult? Function()?  unknown,}) {final _that = this;
switch (_that) {
case SupportDto_Yes() when yes != null:
return yes();case SupportDto_No() when no != null:
return no(_that.reason);case SupportDto_Unknown() when unknown != null:
return unknown();case _:
  return null;

}
}

}

/// @nodoc


class SupportDto_Yes extends SupportDto {
  const SupportDto_Yes(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is SupportDto_Yes);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'SupportDto.yes()';
}


}




/// @nodoc


class SupportDto_No extends SupportDto {
  const SupportDto_No({required this.reason}): super._();
  

/// Why.
 final  UnsupportedReasonDto reason;

/// Create a copy of SupportDto
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$SupportDto_NoCopyWith<SupportDto_No> get copyWith => _$SupportDto_NoCopyWithImpl<SupportDto_No>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is SupportDto_No&&(identical(other.reason, reason) || other.reason == reason));
}


@override
int get hashCode {
    return Object.hash(runtimeType,reason);
}

@override
String toString() {
    return 'SupportDto.no(reason: $reason)';
}


}

/// @nodoc
abstract mixin class $SupportDto_NoCopyWith<$Res> implements $SupportDtoCopyWith<$Res> {
  factory $SupportDto_NoCopyWith(SupportDto_No value, $Res Function(SupportDto_No) _then) = _$SupportDto_NoCopyWithImpl;
@useResult
$Res call({
 UnsupportedReasonDto reason
});


$UnsupportedReasonDtoCopyWith<$Res> get reason;

}
/// @nodoc
class _$SupportDto_NoCopyWithImpl<$Res>
    implements $SupportDto_NoCopyWith<$Res> {
  _$SupportDto_NoCopyWithImpl(this._self, this._then);

  final SupportDto_No _self;
  final $Res Function(SupportDto_No) _then;

/// Create a copy of SupportDto
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? reason = null,}) {
  return _then(SupportDto_No(
reason: null == reason ? _self.reason : reason // ignore: cast_nullable_to_non_nullable
as UnsupportedReasonDto,
  ));
}

/// Create a copy of SupportDto
/// with the given fields replaced by the non-null parameter values.
@override
@pragma('vm:prefer-inline')
$UnsupportedReasonDtoCopyWith<$Res> get reason {
  
  return $UnsupportedReasonDtoCopyWith<$Res>(_self.reason, (value) {
    return _then(_self.copyWith(reason: value));
  });
}
}

/// @nodoc


class SupportDto_Unknown extends SupportDto {
  const SupportDto_Unknown(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is SupportDto_Unknown);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'SupportDto.unknown()';
}


}




/// @nodoc
mixin _$UiEvent {





@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is UiEvent);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'UiEvent()';
}


}

/// @nodoc
class $UiEventCopyWith<$Res>  {
$UiEventCopyWith(UiEvent _, $Res Function(UiEvent) __);
}


/// Adds pattern-matching-related methods to [UiEvent].
extension UiEventPatterns on UiEvent {
/// A variant of `map` that fallback to returning `orElse`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeMap<TResult extends Object?>({TResult Function( UiEvent_ServerChanged value)?  serverChanged,TResult Function( UiEvent_SessionUpsert value)?  sessionUpsert,TResult Function( UiEvent_SessionStatus value)?  sessionStatus,TResult Function( UiEvent_SessionRemoved value)?  sessionRemoved,TResult Function( UiEvent_ProbeProgress value)?  probeProgress,TResult Function( UiEvent_MediaReady value)?  mediaReady,TResult Function( UiEvent_ChatChanged value)?  chatChanged,TResult Function( UiEvent_MessagesChanged value)?  messagesChanged,TResult Function( UiEvent_ChatRemoved value)?  chatRemoved,TResult Function( UiEvent_ContactAvatars value)?  contactAvatars,TResult Function( UiEvent_Error value)?  error,required TResult orElse(),}){
final _that = this;
switch (_that) {
case UiEvent_ServerChanged() when serverChanged != null:
return serverChanged(_that);case UiEvent_SessionUpsert() when sessionUpsert != null:
return sessionUpsert(_that);case UiEvent_SessionStatus() when sessionStatus != null:
return sessionStatus(_that);case UiEvent_SessionRemoved() when sessionRemoved != null:
return sessionRemoved(_that);case UiEvent_ProbeProgress() when probeProgress != null:
return probeProgress(_that);case UiEvent_MediaReady() when mediaReady != null:
return mediaReady(_that);case UiEvent_ChatChanged() when chatChanged != null:
return chatChanged(_that);case UiEvent_MessagesChanged() when messagesChanged != null:
return messagesChanged(_that);case UiEvent_ChatRemoved() when chatRemoved != null:
return chatRemoved(_that);case UiEvent_ContactAvatars() when contactAvatars != null:
return contactAvatars(_that);case UiEvent_Error() when error != null:
return error(_that);case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// Callbacks receives the raw object, upcasted.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case final Subclass2 value:
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult map<TResult extends Object?>({required TResult Function( UiEvent_ServerChanged value)  serverChanged,required TResult Function( UiEvent_SessionUpsert value)  sessionUpsert,required TResult Function( UiEvent_SessionStatus value)  sessionStatus,required TResult Function( UiEvent_SessionRemoved value)  sessionRemoved,required TResult Function( UiEvent_ProbeProgress value)  probeProgress,required TResult Function( UiEvent_MediaReady value)  mediaReady,required TResult Function( UiEvent_ChatChanged value)  chatChanged,required TResult Function( UiEvent_MessagesChanged value)  messagesChanged,required TResult Function( UiEvent_ChatRemoved value)  chatRemoved,required TResult Function( UiEvent_ContactAvatars value)  contactAvatars,required TResult Function( UiEvent_Error value)  error,}){
final _that = this;
switch (_that) {
case UiEvent_ServerChanged():
return serverChanged(_that);case UiEvent_SessionUpsert():
return sessionUpsert(_that);case UiEvent_SessionStatus():
return sessionStatus(_that);case UiEvent_SessionRemoved():
return sessionRemoved(_that);case UiEvent_ProbeProgress():
return probeProgress(_that);case UiEvent_MediaReady():
return mediaReady(_that);case UiEvent_ChatChanged():
return chatChanged(_that);case UiEvent_MessagesChanged():
return messagesChanged(_that);case UiEvent_ChatRemoved():
return chatRemoved(_that);case UiEvent_ContactAvatars():
return contactAvatars(_that);case UiEvent_Error():
return error(_that);}
}
/// A variant of `map` that fallback to returning `null`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? mapOrNull<TResult extends Object?>({TResult? Function( UiEvent_ServerChanged value)?  serverChanged,TResult? Function( UiEvent_SessionUpsert value)?  sessionUpsert,TResult? Function( UiEvent_SessionStatus value)?  sessionStatus,TResult? Function( UiEvent_SessionRemoved value)?  sessionRemoved,TResult? Function( UiEvent_ProbeProgress value)?  probeProgress,TResult? Function( UiEvent_MediaReady value)?  mediaReady,TResult? Function( UiEvent_ChatChanged value)?  chatChanged,TResult? Function( UiEvent_MessagesChanged value)?  messagesChanged,TResult? Function( UiEvent_ChatRemoved value)?  chatRemoved,TResult? Function( UiEvent_ContactAvatars value)?  contactAvatars,TResult? Function( UiEvent_Error value)?  error,}){
final _that = this;
switch (_that) {
case UiEvent_ServerChanged() when serverChanged != null:
return serverChanged(_that);case UiEvent_SessionUpsert() when sessionUpsert != null:
return sessionUpsert(_that);case UiEvent_SessionStatus() when sessionStatus != null:
return sessionStatus(_that);case UiEvent_SessionRemoved() when sessionRemoved != null:
return sessionRemoved(_that);case UiEvent_ProbeProgress() when probeProgress != null:
return probeProgress(_that);case UiEvent_MediaReady() when mediaReady != null:
return mediaReady(_that);case UiEvent_ChatChanged() when chatChanged != null:
return chatChanged(_that);case UiEvent_MessagesChanged() when messagesChanged != null:
return messagesChanged(_that);case UiEvent_ChatRemoved() when chatRemoved != null:
return chatRemoved(_that);case UiEvent_ContactAvatars() when contactAvatars != null:
return contactAvatars(_that);case UiEvent_Error() when error != null:
return error(_that);case _:
  return null;

}
}
/// A variant of `when` that fallback to an `orElse` callback.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeWhen<TResult extends Object?>({TResult Function( ServerDto field0)?  serverChanged,TResult Function( SessionDto field0)?  sessionUpsert,TResult Function( SessionRef session,  SessionStatusDto status,  StatusDataDto statusData,  PlatformInt64? statusAt)?  sessionStatus,TResult Function( SessionRef field0)?  sessionRemoved,TResult Function( String requestId,  ProbeStepDto step,  ProbeStateDto state)?  probeProgress,TResult Function( MsgRef msg,  MediaVariant variant,  String path,  int? width,  int? height)?  mediaReady,TResult Function( ChatRef chat,  PlatformInt64 lastTs,  PlatformInt64 pk)?  chatChanged,TResult Function( ChatRef chat,  Int64List pks)?  messagesChanged,TResult Function( ChatRef chat,  ChatRef? mergedInto)?  chatRemoved,TResult Function( SessionRef session,  List<String> ids)?  contactAvatars,TResult Function( BridgeError field0)?  error,required TResult orElse(),}) {final _that = this;
switch (_that) {
case UiEvent_ServerChanged() when serverChanged != null:
return serverChanged(_that.field0);case UiEvent_SessionUpsert() when sessionUpsert != null:
return sessionUpsert(_that.field0);case UiEvent_SessionStatus() when sessionStatus != null:
return sessionStatus(_that.session,_that.status,_that.statusData,_that.statusAt);case UiEvent_SessionRemoved() when sessionRemoved != null:
return sessionRemoved(_that.field0);case UiEvent_ProbeProgress() when probeProgress != null:
return probeProgress(_that.requestId,_that.step,_that.state);case UiEvent_MediaReady() when mediaReady != null:
return mediaReady(_that.msg,_that.variant,_that.path,_that.width,_that.height);case UiEvent_ChatChanged() when chatChanged != null:
return chatChanged(_that.chat,_that.lastTs,_that.pk);case UiEvent_MessagesChanged() when messagesChanged != null:
return messagesChanged(_that.chat,_that.pks);case UiEvent_ChatRemoved() when chatRemoved != null:
return chatRemoved(_that.chat,_that.mergedInto);case UiEvent_ContactAvatars() when contactAvatars != null:
return contactAvatars(_that.session,_that.ids);case UiEvent_Error() when error != null:
return error(_that.field0);case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// As opposed to `map`, this offers destructuring.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case Subclass2(:final field2):
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult when<TResult extends Object?>({required TResult Function( ServerDto field0)  serverChanged,required TResult Function( SessionDto field0)  sessionUpsert,required TResult Function( SessionRef session,  SessionStatusDto status,  StatusDataDto statusData,  PlatformInt64? statusAt)  sessionStatus,required TResult Function( SessionRef field0)  sessionRemoved,required TResult Function( String requestId,  ProbeStepDto step,  ProbeStateDto state)  probeProgress,required TResult Function( MsgRef msg,  MediaVariant variant,  String path,  int? width,  int? height)  mediaReady,required TResult Function( ChatRef chat,  PlatformInt64 lastTs,  PlatformInt64 pk)  chatChanged,required TResult Function( ChatRef chat,  Int64List pks)  messagesChanged,required TResult Function( ChatRef chat,  ChatRef? mergedInto)  chatRemoved,required TResult Function( SessionRef session,  List<String> ids)  contactAvatars,required TResult Function( BridgeError field0)  error,}) {final _that = this;
switch (_that) {
case UiEvent_ServerChanged():
return serverChanged(_that.field0);case UiEvent_SessionUpsert():
return sessionUpsert(_that.field0);case UiEvent_SessionStatus():
return sessionStatus(_that.session,_that.status,_that.statusData,_that.statusAt);case UiEvent_SessionRemoved():
return sessionRemoved(_that.field0);case UiEvent_ProbeProgress():
return probeProgress(_that.requestId,_that.step,_that.state);case UiEvent_MediaReady():
return mediaReady(_that.msg,_that.variant,_that.path,_that.width,_that.height);case UiEvent_ChatChanged():
return chatChanged(_that.chat,_that.lastTs,_that.pk);case UiEvent_MessagesChanged():
return messagesChanged(_that.chat,_that.pks);case UiEvent_ChatRemoved():
return chatRemoved(_that.chat,_that.mergedInto);case UiEvent_ContactAvatars():
return contactAvatars(_that.session,_that.ids);case UiEvent_Error():
return error(_that.field0);}
}
/// A variant of `when` that fallback to returning `null`
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? whenOrNull<TResult extends Object?>({TResult? Function( ServerDto field0)?  serverChanged,TResult? Function( SessionDto field0)?  sessionUpsert,TResult? Function( SessionRef session,  SessionStatusDto status,  StatusDataDto statusData,  PlatformInt64? statusAt)?  sessionStatus,TResult? Function( SessionRef field0)?  sessionRemoved,TResult? Function( String requestId,  ProbeStepDto step,  ProbeStateDto state)?  probeProgress,TResult? Function( MsgRef msg,  MediaVariant variant,  String path,  int? width,  int? height)?  mediaReady,TResult? Function( ChatRef chat,  PlatformInt64 lastTs,  PlatformInt64 pk)?  chatChanged,TResult? Function( ChatRef chat,  Int64List pks)?  messagesChanged,TResult? Function( ChatRef chat,  ChatRef? mergedInto)?  chatRemoved,TResult? Function( SessionRef session,  List<String> ids)?  contactAvatars,TResult? Function( BridgeError field0)?  error,}) {final _that = this;
switch (_that) {
case UiEvent_ServerChanged() when serverChanged != null:
return serverChanged(_that.field0);case UiEvent_SessionUpsert() when sessionUpsert != null:
return sessionUpsert(_that.field0);case UiEvent_SessionStatus() when sessionStatus != null:
return sessionStatus(_that.session,_that.status,_that.statusData,_that.statusAt);case UiEvent_SessionRemoved() when sessionRemoved != null:
return sessionRemoved(_that.field0);case UiEvent_ProbeProgress() when probeProgress != null:
return probeProgress(_that.requestId,_that.step,_that.state);case UiEvent_MediaReady() when mediaReady != null:
return mediaReady(_that.msg,_that.variant,_that.path,_that.width,_that.height);case UiEvent_ChatChanged() when chatChanged != null:
return chatChanged(_that.chat,_that.lastTs,_that.pk);case UiEvent_MessagesChanged() when messagesChanged != null:
return messagesChanged(_that.chat,_that.pks);case UiEvent_ChatRemoved() when chatRemoved != null:
return chatRemoved(_that.chat,_that.mergedInto);case UiEvent_ContactAvatars() when contactAvatars != null:
return contactAvatars(_that.session,_that.ids);case UiEvent_Error() when error != null:
return error(_that.field0);case _:
  return null;

}
}

}

/// @nodoc


class UiEvent_ServerChanged extends UiEvent {
  const UiEvent_ServerChanged(this.field0): super._();
  

 final  ServerDto field0;

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$UiEvent_ServerChangedCopyWith<UiEvent_ServerChanged> get copyWith => _$UiEvent_ServerChangedCopyWithImpl<UiEvent_ServerChanged>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is UiEvent_ServerChanged&&(identical(other.field0, field0) || other.field0 == field0));
}


@override
int get hashCode {
    return Object.hash(runtimeType,field0);
}

@override
String toString() {
    return 'UiEvent.serverChanged(field0: $field0)';
}


}

/// @nodoc
abstract mixin class $UiEvent_ServerChangedCopyWith<$Res> implements $UiEventCopyWith<$Res> {
  factory $UiEvent_ServerChangedCopyWith(UiEvent_ServerChanged value, $Res Function(UiEvent_ServerChanged) _then) = _$UiEvent_ServerChangedCopyWithImpl;
@useResult
$Res call({
 ServerDto field0
});




}
/// @nodoc
class _$UiEvent_ServerChangedCopyWithImpl<$Res>
    implements $UiEvent_ServerChangedCopyWith<$Res> {
  _$UiEvent_ServerChangedCopyWithImpl(this._self, this._then);

  final UiEvent_ServerChanged _self;
  final $Res Function(UiEvent_ServerChanged) _then;

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? field0 = null,}) {
  return _then(UiEvent_ServerChanged(
null == field0 ? _self.field0 : field0 // ignore: cast_nullable_to_non_nullable
as ServerDto,
  ));
}


}

/// @nodoc


class UiEvent_SessionUpsert extends UiEvent {
  const UiEvent_SessionUpsert(this.field0): super._();
  

 final  SessionDto field0;

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$UiEvent_SessionUpsertCopyWith<UiEvent_SessionUpsert> get copyWith => _$UiEvent_SessionUpsertCopyWithImpl<UiEvent_SessionUpsert>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is UiEvent_SessionUpsert&&(identical(other.field0, field0) || other.field0 == field0));
}


@override
int get hashCode {
    return Object.hash(runtimeType,field0);
}

@override
String toString() {
    return 'UiEvent.sessionUpsert(field0: $field0)';
}


}

/// @nodoc
abstract mixin class $UiEvent_SessionUpsertCopyWith<$Res> implements $UiEventCopyWith<$Res> {
  factory $UiEvent_SessionUpsertCopyWith(UiEvent_SessionUpsert value, $Res Function(UiEvent_SessionUpsert) _then) = _$UiEvent_SessionUpsertCopyWithImpl;
@useResult
$Res call({
 SessionDto field0
});




}
/// @nodoc
class _$UiEvent_SessionUpsertCopyWithImpl<$Res>
    implements $UiEvent_SessionUpsertCopyWith<$Res> {
  _$UiEvent_SessionUpsertCopyWithImpl(this._self, this._then);

  final UiEvent_SessionUpsert _self;
  final $Res Function(UiEvent_SessionUpsert) _then;

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? field0 = null,}) {
  return _then(UiEvent_SessionUpsert(
null == field0 ? _self.field0 : field0 // ignore: cast_nullable_to_non_nullable
as SessionDto,
  ));
}


}

/// @nodoc


class UiEvent_SessionStatus extends UiEvent {
  const UiEvent_SessionStatus({required this.session, required this.status, required this.statusData, this.statusAt}): super._();
  

/// The session.
 final  SessionRef session;
/// Like [`SessionDto::status`].
 final  SessionStatusDto status;
/// Like [`SessionDto::status_data`].
 final  StatusDataDto statusData;
/// Like [`SessionDto::status_at`].
 final  PlatformInt64? statusAt;

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$UiEvent_SessionStatusCopyWith<UiEvent_SessionStatus> get copyWith => _$UiEvent_SessionStatusCopyWithImpl<UiEvent_SessionStatus>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is UiEvent_SessionStatus&&(identical(other.session, session) || other.session == session)&&(identical(other.status, status) || other.status == status)&&(identical(other.statusData, statusData) || other.statusData == statusData)&&(identical(other.statusAt, statusAt) || other.statusAt == statusAt));
}


@override
int get hashCode {
    return Object.hash(runtimeType,session,status,statusData,statusAt);
}

@override
String toString() {
    return 'UiEvent.sessionStatus(session: $session, status: $status, statusData: $statusData, statusAt: $statusAt)';
}


}

/// @nodoc
abstract mixin class $UiEvent_SessionStatusCopyWith<$Res> implements $UiEventCopyWith<$Res> {
  factory $UiEvent_SessionStatusCopyWith(UiEvent_SessionStatus value, $Res Function(UiEvent_SessionStatus) _then) = _$UiEvent_SessionStatusCopyWithImpl;
@useResult
$Res call({
 SessionRef session, SessionStatusDto status, StatusDataDto statusData, PlatformInt64? statusAt
});


$SessionStatusDtoCopyWith<$Res> get status;$StatusDataDtoCopyWith<$Res> get statusData;

}
/// @nodoc
class _$UiEvent_SessionStatusCopyWithImpl<$Res>
    implements $UiEvent_SessionStatusCopyWith<$Res> {
  _$UiEvent_SessionStatusCopyWithImpl(this._self, this._then);

  final UiEvent_SessionStatus _self;
  final $Res Function(UiEvent_SessionStatus) _then;

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? session = null,Object? status = null,Object? statusData = null,Object? statusAt = freezed,}) {
  return _then(UiEvent_SessionStatus(
session: null == session ? _self.session : session // ignore: cast_nullable_to_non_nullable
as SessionRef,status: null == status ? _self.status : status // ignore: cast_nullable_to_non_nullable
as SessionStatusDto,statusData: null == statusData ? _self.statusData : statusData // ignore: cast_nullable_to_non_nullable
as StatusDataDto,statusAt: freezed == statusAt ? _self.statusAt : statusAt // ignore: cast_nullable_to_non_nullable
as PlatformInt64?,
  ));
}

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@override
@pragma('vm:prefer-inline')
$SessionStatusDtoCopyWith<$Res> get status {
  
  return $SessionStatusDtoCopyWith<$Res>(_self.status, (value) {
    return _then(_self.copyWith(status: value));
  });
}/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@override
@pragma('vm:prefer-inline')
$StatusDataDtoCopyWith<$Res> get statusData {
  
  return $StatusDataDtoCopyWith<$Res>(_self.statusData, (value) {
    return _then(_self.copyWith(statusData: value));
  });
}
}

/// @nodoc


class UiEvent_SessionRemoved extends UiEvent {
  const UiEvent_SessionRemoved(this.field0): super._();
  

 final  SessionRef field0;

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$UiEvent_SessionRemovedCopyWith<UiEvent_SessionRemoved> get copyWith => _$UiEvent_SessionRemovedCopyWithImpl<UiEvent_SessionRemoved>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is UiEvent_SessionRemoved&&(identical(other.field0, field0) || other.field0 == field0));
}


@override
int get hashCode {
    return Object.hash(runtimeType,field0);
}

@override
String toString() {
    return 'UiEvent.sessionRemoved(field0: $field0)';
}


}

/// @nodoc
abstract mixin class $UiEvent_SessionRemovedCopyWith<$Res> implements $UiEventCopyWith<$Res> {
  factory $UiEvent_SessionRemovedCopyWith(UiEvent_SessionRemoved value, $Res Function(UiEvent_SessionRemoved) _then) = _$UiEvent_SessionRemovedCopyWithImpl;
@useResult
$Res call({
 SessionRef field0
});




}
/// @nodoc
class _$UiEvent_SessionRemovedCopyWithImpl<$Res>
    implements $UiEvent_SessionRemovedCopyWith<$Res> {
  _$UiEvent_SessionRemovedCopyWithImpl(this._self, this._then);

  final UiEvent_SessionRemoved _self;
  final $Res Function(UiEvent_SessionRemoved) _then;

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? field0 = null,}) {
  return _then(UiEvent_SessionRemoved(
null == field0 ? _self.field0 : field0 // ignore: cast_nullable_to_non_nullable
as SessionRef,
  ));
}


}

/// @nodoc


class UiEvent_ProbeProgress extends UiEvent {
  const UiEvent_ProbeProgress({required this.requestId, required this.step, required this.state}): super._();
  

/// From [`AddServerInput::request_id`].
 final  String requestId;
/// The step.
 final  ProbeStepDto step;
/// How far it got.
 final  ProbeStateDto state;

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$UiEvent_ProbeProgressCopyWith<UiEvent_ProbeProgress> get copyWith => _$UiEvent_ProbeProgressCopyWithImpl<UiEvent_ProbeProgress>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is UiEvent_ProbeProgress&&(identical(other.requestId, requestId) || other.requestId == requestId)&&(identical(other.step, step) || other.step == step)&&(identical(other.state, state) || other.state == state));
}


@override
int get hashCode {
    return Object.hash(runtimeType,requestId,step,state);
}

@override
String toString() {
    return 'UiEvent.probeProgress(requestId: $requestId, step: $step, state: $state)';
}


}

/// @nodoc
abstract mixin class $UiEvent_ProbeProgressCopyWith<$Res> implements $UiEventCopyWith<$Res> {
  factory $UiEvent_ProbeProgressCopyWith(UiEvent_ProbeProgress value, $Res Function(UiEvent_ProbeProgress) _then) = _$UiEvent_ProbeProgressCopyWithImpl;
@useResult
$Res call({
 String requestId, ProbeStepDto step, ProbeStateDto state
});




}
/// @nodoc
class _$UiEvent_ProbeProgressCopyWithImpl<$Res>
    implements $UiEvent_ProbeProgressCopyWith<$Res> {
  _$UiEvent_ProbeProgressCopyWithImpl(this._self, this._then);

  final UiEvent_ProbeProgress _self;
  final $Res Function(UiEvent_ProbeProgress) _then;

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? requestId = null,Object? step = null,Object? state = null,}) {
  return _then(UiEvent_ProbeProgress(
requestId: null == requestId ? _self.requestId : requestId // ignore: cast_nullable_to_non_nullable
as String,step: null == step ? _self.step : step // ignore: cast_nullable_to_non_nullable
as ProbeStepDto,state: null == state ? _self.state : state // ignore: cast_nullable_to_non_nullable
as ProbeStateDto,
  ));
}


}

/// @nodoc


class UiEvent_MediaReady extends UiEvent {
  const UiEvent_MediaReady({required this.msg, required this.variant, required this.path, this.width, this.height}): super._();
  

/// The message.
 final  MsgRef msg;
/// Which file.
 final  MediaVariant variant;
/// Where it is: an absolute path.
 final  String path;
/// Like [`MediaFileDto::width`].
 final  int? width;
/// Like [`MediaFileDto::height`].
 final  int? height;

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$UiEvent_MediaReadyCopyWith<UiEvent_MediaReady> get copyWith => _$UiEvent_MediaReadyCopyWithImpl<UiEvent_MediaReady>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is UiEvent_MediaReady&&(identical(other.msg, msg) || other.msg == msg)&&(identical(other.variant, variant) || other.variant == variant)&&(identical(other.path, path) || other.path == path)&&(identical(other.width, width) || other.width == width)&&(identical(other.height, height) || other.height == height));
}


@override
int get hashCode {
    return Object.hash(runtimeType,msg,variant,path,width,height);
}

@override
String toString() {
    return 'UiEvent.mediaReady(msg: $msg, variant: $variant, path: $path, width: $width, height: $height)';
}


}

/// @nodoc
abstract mixin class $UiEvent_MediaReadyCopyWith<$Res> implements $UiEventCopyWith<$Res> {
  factory $UiEvent_MediaReadyCopyWith(UiEvent_MediaReady value, $Res Function(UiEvent_MediaReady) _then) = _$UiEvent_MediaReadyCopyWithImpl;
@useResult
$Res call({
 MsgRef msg, MediaVariant variant, String path, int? width, int? height
});




}
/// @nodoc
class _$UiEvent_MediaReadyCopyWithImpl<$Res>
    implements $UiEvent_MediaReadyCopyWith<$Res> {
  _$UiEvent_MediaReadyCopyWithImpl(this._self, this._then);

  final UiEvent_MediaReady _self;
  final $Res Function(UiEvent_MediaReady) _then;

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? msg = null,Object? variant = null,Object? path = null,Object? width = freezed,Object? height = freezed,}) {
  return _then(UiEvent_MediaReady(
msg: null == msg ? _self.msg : msg // ignore: cast_nullable_to_non_nullable
as MsgRef,variant: null == variant ? _self.variant : variant // ignore: cast_nullable_to_non_nullable
as MediaVariant,path: null == path ? _self.path : path // ignore: cast_nullable_to_non_nullable
as String,width: freezed == width ? _self.width : width // ignore: cast_nullable_to_non_nullable
as int?,height: freezed == height ? _self.height : height // ignore: cast_nullable_to_non_nullable
as int?,
  ));
}


}

/// @nodoc


class UiEvent_ChatChanged extends UiEvent {
  const UiEvent_ChatChanged({required this.chat, required this.lastTs, required this.pk}): super._();
  

/// The chat.
 final  ChatRef chat;
/// Its last message's time now, like [`ChatRowDto::last_ts`].
 final  PlatformInt64 lastTs;
/// Like [`ChatRowDto::pk`]: with `last_ts`, where it goes.
 final  PlatformInt64 pk;

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$UiEvent_ChatChangedCopyWith<UiEvent_ChatChanged> get copyWith => _$UiEvent_ChatChangedCopyWithImpl<UiEvent_ChatChanged>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is UiEvent_ChatChanged&&(identical(other.chat, chat) || other.chat == chat)&&(identical(other.lastTs, lastTs) || other.lastTs == lastTs)&&(identical(other.pk, pk) || other.pk == pk));
}


@override
int get hashCode {
    return Object.hash(runtimeType,chat,lastTs,pk);
}

@override
String toString() {
    return 'UiEvent.chatChanged(chat: $chat, lastTs: $lastTs, pk: $pk)';
}


}

/// @nodoc
abstract mixin class $UiEvent_ChatChangedCopyWith<$Res> implements $UiEventCopyWith<$Res> {
  factory $UiEvent_ChatChangedCopyWith(UiEvent_ChatChanged value, $Res Function(UiEvent_ChatChanged) _then) = _$UiEvent_ChatChangedCopyWithImpl;
@useResult
$Res call({
 ChatRef chat, PlatformInt64 lastTs, PlatformInt64 pk
});




}
/// @nodoc
class _$UiEvent_ChatChangedCopyWithImpl<$Res>
    implements $UiEvent_ChatChangedCopyWith<$Res> {
  _$UiEvent_ChatChangedCopyWithImpl(this._self, this._then);

  final UiEvent_ChatChanged _self;
  final $Res Function(UiEvent_ChatChanged) _then;

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? chat = null,Object? lastTs = null,Object? pk = null,}) {
  return _then(UiEvent_ChatChanged(
chat: null == chat ? _self.chat : chat // ignore: cast_nullable_to_non_nullable
as ChatRef,lastTs: null == lastTs ? _self.lastTs : lastTs // ignore: cast_nullable_to_non_nullable
as PlatformInt64,pk: null == pk ? _self.pk : pk // ignore: cast_nullable_to_non_nullable
as PlatformInt64,
  ));
}


}

/// @nodoc


class UiEvent_MessagesChanged extends UiEvent {
  const UiEvent_MessagesChanged({required this.chat, required this.pks}): super._();
  

/// The chat, as the inbox names it.
 final  ChatRef chat;
/// The messages' row ids, like [`MessageDto::pk`]. Empty means
/// "too many to tell".
 final  Int64List pks;

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$UiEvent_MessagesChangedCopyWith<UiEvent_MessagesChanged> get copyWith => _$UiEvent_MessagesChangedCopyWithImpl<UiEvent_MessagesChanged>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is UiEvent_MessagesChanged&&(identical(other.chat, chat) || other.chat == chat)&&const DeepCollectionEquality().equals(other.pks, pks));
}


@override
int get hashCode {
    return Object.hash(runtimeType,chat,const DeepCollectionEquality().hash(pks));
}

@override
String toString() {
    return 'UiEvent.messagesChanged(chat: $chat, pks: $pks)';
}


}

/// @nodoc
abstract mixin class $UiEvent_MessagesChangedCopyWith<$Res> implements $UiEventCopyWith<$Res> {
  factory $UiEvent_MessagesChangedCopyWith(UiEvent_MessagesChanged value, $Res Function(UiEvent_MessagesChanged) _then) = _$UiEvent_MessagesChangedCopyWithImpl;
@useResult
$Res call({
 ChatRef chat, Int64List pks
});




}
/// @nodoc
class _$UiEvent_MessagesChangedCopyWithImpl<$Res>
    implements $UiEvent_MessagesChangedCopyWith<$Res> {
  _$UiEvent_MessagesChangedCopyWithImpl(this._self, this._then);

  final UiEvent_MessagesChanged _self;
  final $Res Function(UiEvent_MessagesChanged) _then;

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? chat = null,Object? pks = null,}) {
  return _then(UiEvent_MessagesChanged(
chat: null == chat ? _self.chat : chat // ignore: cast_nullable_to_non_nullable
as ChatRef,pks: null == pks ? _self.pks : pks // ignore: cast_nullable_to_non_nullable
as Int64List,
  ));
}


}

/// @nodoc


class UiEvent_ChatRemoved extends UiEvent {
  const UiEvent_ChatRemoved({required this.chat, this.mergedInto}): super._();
  

/// The chat that is gone.
 final  ChatRef chat;
/// The chat of the same person that its messages are in now. A view
/// that shows the old one switches to it.
 final  ChatRef? mergedInto;

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$UiEvent_ChatRemovedCopyWith<UiEvent_ChatRemoved> get copyWith => _$UiEvent_ChatRemovedCopyWithImpl<UiEvent_ChatRemoved>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is UiEvent_ChatRemoved&&(identical(other.chat, chat) || other.chat == chat)&&(identical(other.mergedInto, mergedInto) || other.mergedInto == mergedInto));
}


@override
int get hashCode {
    return Object.hash(runtimeType,chat,mergedInto);
}

@override
String toString() {
    return 'UiEvent.chatRemoved(chat: $chat, mergedInto: $mergedInto)';
}


}

/// @nodoc
abstract mixin class $UiEvent_ChatRemovedCopyWith<$Res> implements $UiEventCopyWith<$Res> {
  factory $UiEvent_ChatRemovedCopyWith(UiEvent_ChatRemoved value, $Res Function(UiEvent_ChatRemoved) _then) = _$UiEvent_ChatRemovedCopyWithImpl;
@useResult
$Res call({
 ChatRef chat, ChatRef? mergedInto
});




}
/// @nodoc
class _$UiEvent_ChatRemovedCopyWithImpl<$Res>
    implements $UiEvent_ChatRemovedCopyWith<$Res> {
  _$UiEvent_ChatRemovedCopyWithImpl(this._self, this._then);

  final UiEvent_ChatRemoved _self;
  final $Res Function(UiEvent_ChatRemoved) _then;

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? chat = null,Object? mergedInto = freezed,}) {
  return _then(UiEvent_ChatRemoved(
chat: null == chat ? _self.chat : chat // ignore: cast_nullable_to_non_nullable
as ChatRef,mergedInto: freezed == mergedInto ? _self.mergedInto : mergedInto // ignore: cast_nullable_to_non_nullable
as ChatRef?,
  ));
}


}

/// @nodoc


class UiEvent_ContactAvatars extends UiEvent {
  const UiEvent_ContactAvatars({required this.session, required  List<String> ids}): _ids = ids,super._();
  

/// The session.
 final  SessionRef session;
/// Their ids.
 final  List<String> _ids;
/// Their ids.
 List<String> get ids {
  if (_ids is EqualUnmodifiableListView) return _ids;
  // ignore: implicit_dynamic_type
  return EqualUnmodifiableListView(_ids);
}


/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$UiEvent_ContactAvatarsCopyWith<UiEvent_ContactAvatars> get copyWith => _$UiEvent_ContactAvatarsCopyWithImpl<UiEvent_ContactAvatars>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is UiEvent_ContactAvatars&&(identical(other.session, session) || other.session == session)&&const DeepCollectionEquality().equals(other.ids, _ids));
}


@override
int get hashCode {
    return Object.hash(runtimeType,session,const DeepCollectionEquality().hash(_ids));
}

@override
String toString() {
    return 'UiEvent.contactAvatars(session: $session, ids: $ids)';
}


}

/// @nodoc
abstract mixin class $UiEvent_ContactAvatarsCopyWith<$Res> implements $UiEventCopyWith<$Res> {
  factory $UiEvent_ContactAvatarsCopyWith(UiEvent_ContactAvatars value, $Res Function(UiEvent_ContactAvatars) _then) = _$UiEvent_ContactAvatarsCopyWithImpl;
@useResult
$Res call({
 SessionRef session, List<String> ids
});




}
/// @nodoc
class _$UiEvent_ContactAvatarsCopyWithImpl<$Res>
    implements $UiEvent_ContactAvatarsCopyWith<$Res> {
  _$UiEvent_ContactAvatarsCopyWithImpl(this._self, this._then);

  final UiEvent_ContactAvatars _self;
  final $Res Function(UiEvent_ContactAvatars) _then;

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? session = null,Object? ids = null,}) {
  return _then(UiEvent_ContactAvatars(
session: null == session ? _self.session : session // ignore: cast_nullable_to_non_nullable
as SessionRef,ids: null == ids ? _self._ids : ids // ignore: cast_nullable_to_non_nullable
as List<String>,
  ));
}


}

/// @nodoc


class UiEvent_Error extends UiEvent {
  const UiEvent_Error(this.field0): super._();
  

 final  BridgeError field0;

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$UiEvent_ErrorCopyWith<UiEvent_Error> get copyWith => _$UiEvent_ErrorCopyWithImpl<UiEvent_Error>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is UiEvent_Error&&(identical(other.field0, field0) || other.field0 == field0));
}


@override
int get hashCode {
    return Object.hash(runtimeType,field0);
}

@override
String toString() {
    return 'UiEvent.error(field0: $field0)';
}


}

/// @nodoc
abstract mixin class $UiEvent_ErrorCopyWith<$Res> implements $UiEventCopyWith<$Res> {
  factory $UiEvent_ErrorCopyWith(UiEvent_Error value, $Res Function(UiEvent_Error) _then) = _$UiEvent_ErrorCopyWithImpl;
@useResult
$Res call({
 BridgeError field0
});




}
/// @nodoc
class _$UiEvent_ErrorCopyWithImpl<$Res>
    implements $UiEvent_ErrorCopyWith<$Res> {
  _$UiEvent_ErrorCopyWithImpl(this._self, this._then);

  final UiEvent_Error _self;
  final $Res Function(UiEvent_Error) _then;

/// Create a copy of UiEvent
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? field0 = null,}) {
  return _then(UiEvent_Error(
null == field0 ? _self.field0 : field0 // ignore: cast_nullable_to_non_nullable
as BridgeError,
  ));
}


}

/// @nodoc
mixin _$UnsupportedReasonDto {





@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is UnsupportedReasonDto);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'UnsupportedReasonDto()';
}


}

/// @nodoc
class $UnsupportedReasonDtoCopyWith<$Res>  {
$UnsupportedReasonDtoCopyWith(UnsupportedReasonDto _, $Res Function(UnsupportedReasonDto) __);
}


/// Adds pattern-matching-related methods to [UnsupportedReasonDto].
extension UnsupportedReasonDtoPatterns on UnsupportedReasonDto {
/// A variant of `map` that fallback to returning `orElse`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeMap<TResult extends Object?>({TResult Function( UnsupportedReasonDto_Engine value)?  engine,TResult Function( UnsupportedReasonDto_VersionTooOld value)?  versionTooOld,TResult Function( UnsupportedReasonDto_Tier value)?  tier,TResult Function( UnsupportedReasonDto_SessionConfig value)?  sessionConfig,TResult Function( UnsupportedReasonDto_Learned value)?  learned,TResult Function( UnsupportedReasonDto_KeyScope value)?  keyScope,required TResult orElse(),}){
final _that = this;
switch (_that) {
case UnsupportedReasonDto_Engine() when engine != null:
return engine(_that);case UnsupportedReasonDto_VersionTooOld() when versionTooOld != null:
return versionTooOld(_that);case UnsupportedReasonDto_Tier() when tier != null:
return tier(_that);case UnsupportedReasonDto_SessionConfig() when sessionConfig != null:
return sessionConfig(_that);case UnsupportedReasonDto_Learned() when learned != null:
return learned(_that);case UnsupportedReasonDto_KeyScope() when keyScope != null:
return keyScope(_that);case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// Callbacks receives the raw object, upcasted.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case final Subclass2 value:
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult map<TResult extends Object?>({required TResult Function( UnsupportedReasonDto_Engine value)  engine,required TResult Function( UnsupportedReasonDto_VersionTooOld value)  versionTooOld,required TResult Function( UnsupportedReasonDto_Tier value)  tier,required TResult Function( UnsupportedReasonDto_SessionConfig value)  sessionConfig,required TResult Function( UnsupportedReasonDto_Learned value)  learned,required TResult Function( UnsupportedReasonDto_KeyScope value)  keyScope,}){
final _that = this;
switch (_that) {
case UnsupportedReasonDto_Engine():
return engine(_that);case UnsupportedReasonDto_VersionTooOld():
return versionTooOld(_that);case UnsupportedReasonDto_Tier():
return tier(_that);case UnsupportedReasonDto_SessionConfig():
return sessionConfig(_that);case UnsupportedReasonDto_Learned():
return learned(_that);case UnsupportedReasonDto_KeyScope():
return keyScope(_that);}
}
/// A variant of `map` that fallback to returning `null`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? mapOrNull<TResult extends Object?>({TResult? Function( UnsupportedReasonDto_Engine value)?  engine,TResult? Function( UnsupportedReasonDto_VersionTooOld value)?  versionTooOld,TResult? Function( UnsupportedReasonDto_Tier value)?  tier,TResult? Function( UnsupportedReasonDto_SessionConfig value)?  sessionConfig,TResult? Function( UnsupportedReasonDto_Learned value)?  learned,TResult? Function( UnsupportedReasonDto_KeyScope value)?  keyScope,}){
final _that = this;
switch (_that) {
case UnsupportedReasonDto_Engine() when engine != null:
return engine(_that);case UnsupportedReasonDto_VersionTooOld() when versionTooOld != null:
return versionTooOld(_that);case UnsupportedReasonDto_Tier() when tier != null:
return tier(_that);case UnsupportedReasonDto_SessionConfig() when sessionConfig != null:
return sessionConfig(_that);case UnsupportedReasonDto_Learned() when learned != null:
return learned(_that);case UnsupportedReasonDto_KeyScope() when keyScope != null:
return keyScope(_that);case _:
  return null;

}
}
/// A variant of `when` that fallback to an `orElse` callback.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeWhen<TResult extends Object?>({TResult Function()?  engine,TResult Function( String min)?  versionTooOld,TResult Function()?  tier,TResult Function()?  sessionConfig,TResult Function()?  learned,TResult Function()?  keyScope,required TResult orElse(),}) {final _that = this;
switch (_that) {
case UnsupportedReasonDto_Engine() when engine != null:
return engine();case UnsupportedReasonDto_VersionTooOld() when versionTooOld != null:
return versionTooOld(_that.min);case UnsupportedReasonDto_Tier() when tier != null:
return tier();case UnsupportedReasonDto_SessionConfig() when sessionConfig != null:
return sessionConfig();case UnsupportedReasonDto_Learned() when learned != null:
return learned();case UnsupportedReasonDto_KeyScope() when keyScope != null:
return keyScope();case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// As opposed to `map`, this offers destructuring.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case Subclass2(:final field2):
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult when<TResult extends Object?>({required TResult Function()  engine,required TResult Function( String min)  versionTooOld,required TResult Function()  tier,required TResult Function()  sessionConfig,required TResult Function()  learned,required TResult Function()  keyScope,}) {final _that = this;
switch (_that) {
case UnsupportedReasonDto_Engine():
return engine();case UnsupportedReasonDto_VersionTooOld():
return versionTooOld(_that.min);case UnsupportedReasonDto_Tier():
return tier();case UnsupportedReasonDto_SessionConfig():
return sessionConfig();case UnsupportedReasonDto_Learned():
return learned();case UnsupportedReasonDto_KeyScope():
return keyScope();}
}
/// A variant of `when` that fallback to returning `null`
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? whenOrNull<TResult extends Object?>({TResult? Function()?  engine,TResult? Function( String min)?  versionTooOld,TResult? Function()?  tier,TResult? Function()?  sessionConfig,TResult? Function()?  learned,TResult? Function()?  keyScope,}) {final _that = this;
switch (_that) {
case UnsupportedReasonDto_Engine() when engine != null:
return engine();case UnsupportedReasonDto_VersionTooOld() when versionTooOld != null:
return versionTooOld(_that.min);case UnsupportedReasonDto_Tier() when tier != null:
return tier();case UnsupportedReasonDto_SessionConfig() when sessionConfig != null:
return sessionConfig();case UnsupportedReasonDto_Learned() when learned != null:
return learned();case UnsupportedReasonDto_KeyScope() when keyScope != null:
return keyScope();case _:
  return null;

}
}

}

/// @nodoc


class UnsupportedReasonDto_Engine extends UnsupportedReasonDto {
  const UnsupportedReasonDto_Engine(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is UnsupportedReasonDto_Engine);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'UnsupportedReasonDto.engine()';
}


}




/// @nodoc


class UnsupportedReasonDto_VersionTooOld extends UnsupportedReasonDto {
  const UnsupportedReasonDto_VersionTooOld({required this.min}): super._();
  

/// The first version that has it.
 final  String min;

/// Create a copy of UnsupportedReasonDto
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$UnsupportedReasonDto_VersionTooOldCopyWith<UnsupportedReasonDto_VersionTooOld> get copyWith => _$UnsupportedReasonDto_VersionTooOldCopyWithImpl<UnsupportedReasonDto_VersionTooOld>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is UnsupportedReasonDto_VersionTooOld&&(identical(other.min, min) || other.min == min));
}


@override
int get hashCode {
    return Object.hash(runtimeType,min);
}

@override
String toString() {
    return 'UnsupportedReasonDto.versionTooOld(min: $min)';
}


}

/// @nodoc
abstract mixin class $UnsupportedReasonDto_VersionTooOldCopyWith<$Res> implements $UnsupportedReasonDtoCopyWith<$Res> {
  factory $UnsupportedReasonDto_VersionTooOldCopyWith(UnsupportedReasonDto_VersionTooOld value, $Res Function(UnsupportedReasonDto_VersionTooOld) _then) = _$UnsupportedReasonDto_VersionTooOldCopyWithImpl;
@useResult
$Res call({
 String min
});




}
/// @nodoc
class _$UnsupportedReasonDto_VersionTooOldCopyWithImpl<$Res>
    implements $UnsupportedReasonDto_VersionTooOldCopyWith<$Res> {
  _$UnsupportedReasonDto_VersionTooOldCopyWithImpl(this._self, this._then);

  final UnsupportedReasonDto_VersionTooOld _self;
  final $Res Function(UnsupportedReasonDto_VersionTooOld) _then;

/// Create a copy of UnsupportedReasonDto
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') $Res call({Object? min = null,}) {
  return _then(UnsupportedReasonDto_VersionTooOld(
min: null == min ? _self.min : min // ignore: cast_nullable_to_non_nullable
as String,
  ));
}


}

/// @nodoc


class UnsupportedReasonDto_Tier extends UnsupportedReasonDto {
  const UnsupportedReasonDto_Tier(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is UnsupportedReasonDto_Tier);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'UnsupportedReasonDto.tier()';
}


}




/// @nodoc


class UnsupportedReasonDto_SessionConfig extends UnsupportedReasonDto {
  const UnsupportedReasonDto_SessionConfig(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is UnsupportedReasonDto_SessionConfig);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'UnsupportedReasonDto.sessionConfig()';
}


}




/// @nodoc


class UnsupportedReasonDto_Learned extends UnsupportedReasonDto {
  const UnsupportedReasonDto_Learned(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is UnsupportedReasonDto_Learned);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'UnsupportedReasonDto.learned()';
}


}




/// @nodoc


class UnsupportedReasonDto_KeyScope extends UnsupportedReasonDto {
  const UnsupportedReasonDto_KeyScope(): super._();
  






@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is UnsupportedReasonDto_KeyScope);
}


@override
int get hashCode => runtimeType.hashCode;

@override
String toString() {
    return 'UnsupportedReasonDto.keyScope()';
}


}




// dart format on
